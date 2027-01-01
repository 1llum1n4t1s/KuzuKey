//! 選択した文章の言い換え。推論は子プロセス（この server を `--rewrite-worker` で起動したもの）が行い、ここでは
//! その起動・停止と、モデルを取得する専用スレッドを扱う。変換エンジンのロックと要求の列には入らない。
//! 入力した文章と案は、ログにもエラーにも書かない。

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use rewrite::model::{self, MODEL};
use rewrite::prompt::Style;
use rewrite::worker::{Failure, Reply, Request};
use shared::proto::{GetRewriteStatusResponse, RewriteRequest, RewriteStyle, RewriteUpdate};
use tokio::sync::mpsc as updates;
use tonic::codegen::tokio_stream::Stream;
use tonic::Status;

use crate::model_fetch::ModelFetch;
use crate::settings::rewrite_enabled;

/// 子プロセスを待つ時間。
#[derive(Clone, Copy)]
pub struct Limits {
    /// 1 要求の期限。過ぎたら要求を失敗にして取り消す（届いた案は残る）。子は終えずに残す。
    pub request: Duration,
    /// 取り消してから、この時間内に応答が無ければ子プロセスを終える。
    pub response: Duration,
    /// モデルを読み終える前の子は応答できないので、こちらを使う（読み込みを無駄にしないため）。
    pub load: Duration,
    /// 要求が無いまま、この時間が過ぎたら子プロセスを終えてメモリを返す。
    pub idle: Duration,
}

const LIMITS: Limits = Limits {
    request: Duration::from_secs(60),
    response: Duration::from_secs(15),
    load: Duration::from_secs(120),
    idle: Duration::from_secs(60),
};
/// 起動した子プロセス。
pub struct Process {
    pub input: Box<dyn Write + Send>,
    pub output: Box<dyn Read + Send>,
    pub kill: Box<dyn FnOnce() + Send>,
}

pub type Launch = Box<dyn FnMut() -> io::Result<Process> + Send>;

type Updates = updates::UnboundedSender<Result<RewriteUpdate, Status>>;

enum Command {
    Start {
        id: u64,
        text: String,
        style: Style,
        updates: Updates,
    },
    Cancel(u64),
    /// `child` 番目の子プロセスの出力の 1 行。`None` は出力の終わり。
    Output {
        child: u64,
        line: Option<String>,
    },
    Stop,
}

/// この server の実行ファイルを、推論の子プロセスとして起動する。
pub fn launch_worker() -> io::Result<Process> {
    use std::os::windows::process::CommandExt as _;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

    let mut child = Command::new(std::env::current_exe()?)
        .arg(rewrite::WORKER_ARGUMENT)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS)
        .spawn()?;
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(io::Error::other("the worker has no pipes"));
    };
    Ok(Process {
        input: Box::new(input),
        output: Box::new(output),
        kill: Box::new(move || {
            let _ = child.kill();
            let _ = child.wait();
        }),
    })
}

/// 子プロセスを持つスレッドへの窓口。
pub struct Supervisor {
    commands: mpsc::Sender<Command>,
    next_id: AtomicU64,
}

impl Supervisor {
    /// `load_failed` は、子プロセスがモデルを読めなかったときに呼ぶ。
    pub fn new(launch: Launch, limits: Limits, load_failed: impl Fn() + Send + 'static) -> Self {
        let (commands, received) = mpsc::channel();
        let manager = Manager {
            launch,
            limits,
            owes: None,
            load_failed: Box::new(load_failed),
            commands: commands.clone(),
            child: None,
            children: 0,
            active: None,
            idle_until: None,
        };
        let spawned = std::thread::Builder::new()
            .name("rewrite-worker".to_string())
            .spawn(move || manager.run(&received));
        if let Err(error) = spawned {
            shared::log_error!("Failed to start the rewrite thread: {error}");
        }
        Self {
            commands,
            next_id: AtomicU64::new(1),
        }
    }

    /// `text` の言い換えを始める。実行中の要求は取り消す。返した stream を捨てると取り消す。
    pub fn start(&self, text: &str, style: Style) -> RewriteStream {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (updates, received) = updates::unbounded_channel();
        let _ = self.commands.send(Command::Start {
            id,
            text: text.to_string(),
            style,
            updates,
        });
        RewriteStream {
            id,
            received,
            commands: self.commands.clone(),
        }
    }

    /// 子プロセスを終える。
    pub fn stop(&self) {
        let _ = self.commands.send(Command::Stop);
    }
}

pub struct RewriteStream {
    id: u64,
    received: updates::UnboundedReceiver<Result<RewriteUpdate, Status>>,
    commands: mpsc::Sender<Command>,
}

impl Stream for RewriteStream {
    type Item = Result<RewriteUpdate, Status>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.received.poll_recv(context)
    }
}

impl Drop for RewriteStream {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Cancel(self.id));
    }
}

struct Running {
    number: u64,
    input: Box<dyn Write + Send>,
    kill: Box<dyn FnOnce() + Send>,
    /// モデルを読み終えた
    loaded: bool,
}

struct Active {
    id: u64,
    /// 入力の前後の空白。子には本文だけを渡し、案に戻す
    prefix: String,
    body: String,
    suffix: String,
    style: Style,
    updates: Updates,
    deadline: Instant,
}

struct Manager {
    launch: Launch,
    limits: Limits,
    load_failed: Box<dyn Fn() + Send>,
    commands: mpsc::Sender<Command>,
    child: Option<Running>,
    children: u64,
    active: Option<Active>,
    /// 取り消しを送った子が、この時刻までに応答しなければ固まったとみなす
    owes: Option<Instant>,
    idle_until: Option<Instant>,
}

impl Manager {
    fn run(mut self, commands: &mpsc::Receiver<Command>) {
        loop {
            let until = [
                self.active.as_ref().map(|active| active.deadline),
                self.owes,
                self.idle(),
            ]
            .into_iter()
            .flatten()
            .min();
            let received = match until {
                Some(until) => {
                    commands.recv_timeout(until.saturating_duration_since(Instant::now()))
                }
                None => commands.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match received {
                Ok(Command::Start {
                    id,
                    text,
                    style,
                    updates,
                }) => self.start(id, &text, style, updates),
                Ok(Command::Cancel(id)) => self.cancel(id),
                Ok(Command::Output { child, line }) => self.output(child, line),
                Ok(Command::Stop) => {
                    self.fail(Status::cancelled("rewriting was turned off"));
                    self.kill();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.expire(Instant::now());
        }
        self.kill();
    }

    /// 無操作で子を終える時刻。要求の実行中と、応答を待っている間は数えない。
    fn idle(&self) -> Option<Instant> {
        self.idle_until
            .filter(|_| self.active.is_none() && self.owes.is_none())
    }

    fn expire(&mut self, now: Instant) {
        if self.active.as_ref().is_some_and(|a| a.deadline <= now) {
            shared::log_error!("The rewrite worker did not finish in time");
            if let Some(id) = self.active.as_ref().map(|active| active.id) {
                self.fail(Status::deadline_exceeded("rewriting took too long"));
                self.idle_until = Some(now + self.limits.idle);
                self.cancel_child(id);
            }
        }
        if self.owes.is_some_and(|owes| owes <= now) {
            shared::log_error!("The rewrite worker stopped responding");
            self.restart();
        } else if self.idle().is_some_and(|idle| idle <= now) {
            self.kill();
        }
    }

    /// 子に取り消しを送り、応答を待ち始める。
    fn cancel_child(&mut self, id: u64) {
        let Some(loaded) = self.child.as_ref().map(|child| child.loaded) else {
            return;
        };
        let limit = if loaded {
            self.limits.response
        } else {
            self.limits.load
        };
        self.owes.get_or_insert(Instant::now() + limit);
        self.send(&Request::Cancel { cancel: id });
    }

    /// 子を終え、実行中の要求があれば新しい子に送り直す。
    fn restart(&mut self) {
        self.kill();
        let request = self.active.as_ref().map(|active| Request::Rewrite {
            id: active.id,
            text: active.body.clone(),
            style: active.style,
        });
        if request.is_some_and(|request| !self.send(&request)) {
            self.fail(Status::unavailable("the rewrite worker is unavailable"));
        }
    }

    fn start(&mut self, id: u64, text: &str, style: Style, updates: Updates) {
        if let Some(previous) = self.active.take() {
            let _ = previous
                .updates
                .send(Err(Status::cancelled("replaced by a newer request")));
            self.cancel_child(previous.id);
        }
        let Some((prefix, body, suffix)) = rewrite::check::input(text) else {
            let _ = updates.send(Err(Status::invalid_argument(
                "the text cannot be rewritten",
            )));
            return;
        };
        self.idle_until = None;
        self.active = Some(Active {
            id,
            prefix: prefix.to_string(),
            body: body.to_string(),
            suffix: suffix.to_string(),
            style,
            updates,
            deadline: Instant::now() + self.limits.request,
        });
        let request = Request::Rewrite {
            id,
            text: body.to_string(),
            style,
        };
        if !self.send(&request) && !self.send(&request) {
            self.fail(Status::unavailable("the rewrite worker is unavailable"));
        }
    }

    /// 子プロセス（無ければ起動する）に 1 行送る。取り消しは、子が無ければ送らない。
    fn send(&mut self, request: &Request) -> bool {
        if self.child.is_none() {
            if matches!(request, Request::Cancel { .. }) {
                return true;
            }
            if let Err(error) = self.spawn() {
                shared::log_error!("Failed to start the rewrite worker: {error}");
                return false;
            }
        }
        let Some(child) = self.child.as_mut() else {
            return false;
        };
        let written = serde_json::to_vec(request)
            .map_err(io::Error::from)
            .and_then(|mut line| {
                line.push(b'\n');
                child.input.write_all(&line)?;
                child.input.flush()
            });
        if written.is_err() {
            self.kill();
        }
        written.is_ok()
    }

    fn spawn(&mut self) -> io::Result<()> {
        let process = (self.launch)()?;
        self.children += 1;
        let number = self.children;
        let commands = self.commands.clone();
        let output = process.output;
        self.child = Some(Running {
            number,
            input: process.input,
            kill: process.kill,
            loaded: false,
        });
        std::thread::Builder::new()
            .name("rewrite-output".to_string())
            .spawn(move || {
                let mut lines = BufReader::new(output).lines();
                while let Some(Ok(line)) = lines.next() {
                    let command = Command::Output {
                        child: number,
                        line: Some(line),
                    };
                    if commands.send(command).is_err() {
                        return;
                    }
                }
                let _ = commands.send(Command::Output {
                    child: number,
                    line: None,
                });
            })?;
        Ok(())
    }

    fn kill(&mut self) {
        self.idle_until = None;
        self.owes = None;
        if let Some(child) = self.child.take() {
            drop(child.input);
            (child.kill)();
        }
    }

    /// 実行中の要求を失敗にする。
    fn fail(&mut self, status: Status) {
        if let Some(active) = self.active.take() {
            let _ = active.updates.send(Err(status));
        }
    }

    /// 実行中の要求が終わったので、無操作の時間を数え始める。
    fn finish(&mut self) {
        self.active = None;
        self.idle_until = Some(Instant::now() + self.limits.idle);
    }

    fn cancel(&mut self, id: u64) {
        if self.active.as_ref().is_some_and(|active| active.id == id) {
            self.finish();
            self.cancel_child(id);
        }
    }

    fn output(&mut self, number: u64, line: Option<String>) {
        if self.child.as_ref().map(|child| child.number) != Some(number) {
            return;
        }
        let Some(line) = line else {
            shared::log_error!("The rewrite worker exited");
            self.kill();
            self.fail(Status::unavailable("the rewrite worker exited"));
            return;
        };
        let current = self.active.as_ref().map(|active| active.id);
        match serde_json::from_str(&line) {
            Ok(Reply::Candidate { id, text }) => {
                if let Some(active) = self.active.as_ref().filter(|active| active.id == id) {
                    let _ = active.updates.send(Ok(RewriteUpdate {
                        text: format!("{}{text}{}", active.prefix, active.suffix),
                    }));
                }
            }
            Ok(Reply::Loaded { .. }) => self.loaded(),
            Ok(Reply::Done { id, .. }) => {
                self.owes = None;
                if current == Some(id) || current.is_none() {
                    self.finish();
                }
            }
            Ok(Reply::Failed { id, error }) => {
                shared::log_error!("The rewrite worker failed: {error:?}");
                let load = error == Failure::Load;
                if load || current == Some(id) {
                    self.kill();
                    self.fail(Status::internal("rewriting failed"));
                } else {
                    self.restart();
                }
                if load {
                    (self.load_failed)();
                }
            }
            Err(_) => {}
        }
    }

    fn loaded(&mut self) {
        if let Some(child) = self.child.as_mut() {
            child.loaded = true;
        }
        if self.owes.is_some() {
            self.owes = Some(Instant::now() + self.limits.response);
        }
    }
}

/// 設定を読んで反映する。オフなら子プロセスを終える。
fn apply_setting(model: &ModelFetch, supervisor: &Supervisor, file: Option<&Path>) {
    model.apply_setting(|| {
        let enabled = rewrite_enabled(file);
        if enabled == Some(false) {
            supervisor.stop();
        }
        enabled
    });
}

pub struct Rewriter {
    settings_file: Option<PathBuf>,
    model: Arc<ModelFetch>,
    supervisor: Arc<Supervisor>,
}

impl Rewriter {
    /// 取得のスレッドを始める。オンならすぐ、モデルを確かめて、無ければ取得する。
    pub fn start(settings_file: Option<PathBuf>) -> Self {
        let enabled = rewrite_enabled(settings_file.as_deref()).unwrap_or(false);
        let model = Arc::new(ModelFetch::new("rewrite", MODEL.size, enabled));
        let distrusted = Arc::clone(&model);
        let supervisor = Arc::new(Supervisor::new(
            Box::new(launch_worker),
            LIMITS,
            move || {
                if let Some(directory) = model::directory() {
                    model::distrust(&MODEL, &directory);
                    distrusted.verify_again();
                }
            },
        ));
        if rewrite::supported() {
            let (model, supervisor, file) = (
                Arc::clone(&model),
                Arc::clone(&supervisor),
                settings_file.clone(),
            );
            let spawned = std::thread::Builder::new()
                .name("rewrite-model".to_string())
                .spawn(move || {
                    let Some(directory) = model::directory() else {
                        model.fail_without_a_place();
                        return;
                    };
                    model.run(
                        &|| apply_setting(&model, &supervisor, file.as_deref()),
                        &|cancelled, progress| {
                            rewrite::download::fetch(&MODEL, &directory, cancelled, progress)
                        },
                        &|| true,
                    );
                });
            if let Err(error) = spawned {
                shared::log_error!("Failed to start the model download thread: {error}");
            }
        }
        Self {
            settings_file,
            model,
            supervisor,
        }
    }

    /// 設定が変わったかもしれない。オフなら取得をやめて、子プロセスを終える。
    pub fn config_changed(&self) {
        apply_setting(&self.model, &self.supervisor, self.settings_file.as_deref());
        self.model.wake();
    }

    /// 言い換えが使える。
    pub fn ready(&self) -> bool {
        rewrite::supported() && self.model.ready()
    }

    /// `retry` は、失敗した取得をもう一度始める。
    pub fn status(&self, retry: bool) -> GetRewriteStatusResponse {
        self.model.status(rewrite::supported(), retry)
    }

    /// # Errors
    /// 使えない状態と、言い換えられない入力。
    #[allow(clippy::result_large_err)]
    pub fn rewrite(&self, request: &RewriteRequest) -> Result<RewriteStream, Status> {
        let text = &request.text;
        let style = match RewriteStyle::try_from(request.style) {
            Ok(RewriteStyle::Polish) => Style::Polish,
            Ok(RewriteStyle::Polite) => Style::Polite,
            Ok(RewriteStyle::Casual) => Style::Casual,
            Ok(RewriteStyle::Concise) => Style::Concise,
            Ok(RewriteStyle::English) => Style::English,
            Ok(RewriteStyle::Japanese) => Style::Japanese,
            Ok(RewriteStyle::Chinese) => Style::Chinese,
            Ok(RewriteStyle::Korean) => Style::Korean,
            Err(_) => return Err(Status::invalid_argument("unknown rewrite style")),
        };
        let _setting = self.model.setting();
        if !self.ready() {
            return Err(Status::failed_precondition("rewriting is not available"));
        }
        if rewrite::check::input(text).is_none() {
            return Err(Status::invalid_argument("the text cannot be rewritten"));
        }
        Ok(self.supervisor.start(text, style))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// 子プロセスの代わり。要求を 1 行ずつ `script` に渡し、返した行を出力する。`None` で終わる。
    fn fake(
        script: impl Fn(Request) -> Option<Vec<Reply>> + Clone + Send + 'static,
        kills: Arc<AtomicUsize>,
    ) -> Launch {
        Box::new(move || {
            let (request_reader, request_writer) = io::pipe()?;
            let (reply_reader, mut reply_writer) = io::pipe()?;
            let script = script.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(request_reader).lines() {
                    let request = serde_json::from_str(&line.unwrap()).unwrap();
                    let Some(replies) = script(request) else {
                        return;
                    };
                    for reply in replies {
                        let mut line = serde_json::to_vec(&reply).unwrap();
                        line.push(b'\n');
                        if reply_writer.write_all(&line).is_err() {
                            return;
                        }
                    }
                }
            });
            let kills = Arc::clone(&kills);
            Ok(Process {
                input: Box::new(request_writer),
                output: Box::new(reply_reader),
                kill: Box::new(move || {
                    kills.fetch_add(1, Ordering::SeqCst);
                }),
            })
        })
    }

    const LONG: Duration = Duration::from_secs(20);

    fn next(stream: &mut RewriteStream) -> Option<Result<RewriteUpdate, Status>> {
        stream.received.blocking_recv()
    }

    fn wait_for(count: &AtomicUsize, value: usize) {
        let start = Instant::now();
        while count.load(Ordering::SeqCst) < value {
            assert!(start.elapsed() < LONG, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn limits(request: u64, response: u64, load: u64, idle: u64) -> Limits {
        Limits {
            request: Duration::from_millis(request),
            response: Duration::from_millis(response),
            load: Duration::from_millis(load),
            idle: Duration::from_millis(idle),
        }
    }

    const LONG_LIMITS: Limits = Limits {
        request: LONG,
        response: LONG,
        load: LONG,
        idle: LONG,
    };

    fn assert_code(stream: &mut RewriteStream, code: tonic::Code) {
        assert_eq!(next(stream).unwrap().unwrap_err().code(), code);
    }

    fn answer(request: Request) -> Option<Vec<Reply>> {
        Some(match request {
            Request::Rewrite { id, text, .. } => vec![
                Reply::Candidate {
                    id,
                    text: format!("{text}です"),
                },
                Reply::Done { id, done: true },
            ],
            Request::Cancel { .. } => Vec::new(),
        })
    }

    /// 実時間の期限と競う場面を、間に合うまでやり直す（正しければ、いつかの回で `true` になる）。
    fn eventually(scenario: impl Fn() -> bool) {
        let start = Instant::now();
        while !scenario() {
            assert!(start.elapsed() < LONG, "timed out");
        }
    }

    #[test]
    fn returns_candidates_with_the_spaces_and_stops_an_idle_child() {
        eventually(|| {
            let kills = Arc::new(AtomicUsize::new(0));
            let supervisor = Supervisor::new(
                fake(answer, Arc::clone(&kills)),
                limits(20_000, 20_000, 20_000, 100),
                || {},
            );
            for _ in 0..2 {
                let mut stream = supervisor.start(" 本文 ", Style::Polite);
                let update = next(&mut stream).unwrap().unwrap();
                assert_eq!(update.text, " 本文です ");
                assert!(next(&mut stream).is_none());
            }
            let kept = kills.load(Ordering::SeqCst) == 0;
            wait_for(&kills, 1);
            kept
        });
    }

    #[test]
    fn dropping_the_stream_or_starting_again_cancels() {
        let cancels = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&cancels);
        let script = move |request| {
            if matches!(request, Request::Cancel { .. }) {
                seen.fetch_add(1, Ordering::SeqCst);
            }
            Some(Vec::new())
        };
        let supervisor = Supervisor::new(fake(script, Arc::default()), LONG_LIMITS, || {});
        let mut first = supervisor.start("一", Style::Polite);
        let second = supervisor.start("二", Style::Polite);
        assert_eq!(
            next(&mut first).unwrap().unwrap_err().code(),
            tonic::Code::Cancelled
        );
        wait_for(&cancels, 1);
        drop(second);
        wait_for(&cancels, 2);
    }

    #[test]
    fn a_slow_child_that_answers_the_cancel_is_kept() {
        eventually(|| {
            let kills = Arc::new(AtomicUsize::new(0));
            let script = |request| match request {
                Request::Rewrite { id: 1, .. } => Some(vec![Reply::Loaded { loaded: true }]),
                Request::Cancel { cancel } => Some(vec![Reply::Done {
                    id: cancel,
                    done: false,
                }]),
                request => answer(request),
            };
            let supervisor = Supervisor::new(
                fake(script, Arc::clone(&kills)),
                limits(200, 200, 20_000, 20_000),
                || {},
            );
            let mut slow = supervisor.start("遅い", Style::Polite);
            assert_code(&mut slow, tonic::Code::DeadlineExceeded);
            std::thread::sleep(Duration::from_millis(500));
            let mut stream = supervisor.start("次", Style::Polite);
            next(&mut stream).unwrap().is_ok() && kills.load(Ordering::SeqCst) == 0
        });
    }

    #[test]
    fn a_stuck_child_is_killed_and_the_request_sent_meanwhile_moves() {
        eventually(|| {
            let kills = Arc::new(AtomicUsize::new(0));
            let killed = Arc::clone(&kills);
            let script = move |request| match request {
                Request::Rewrite { id: 1, .. } => Some(vec![Reply::Loaded { loaded: true }]),
                request if killed.load(Ordering::SeqCst) > 0 => answer(request),
                _ => Some(Vec::new()),
            };
            let supervisor = Supervisor::new(
                fake(script, Arc::clone(&kills)),
                limits(400, 100, 20_000, 20_000),
                || {},
            );
            let mut first = supervisor.start("一", Style::Polite);
            assert_code(&mut first, tonic::Code::DeadlineExceeded);
            let mut second = supervisor.start("二", Style::Polite);
            matches!(next(&mut second), Some(Ok(update)) if update.text == "二です")
                && kills.load(Ordering::SeqCst) == 1
        });
    }

    #[test]
    fn a_loading_child_is_given_longer_but_not_forever() {
        let kills = Arc::new(AtomicUsize::new(0));
        let supervisor = Supervisor::new(
            fake(|_| Some(Vec::new()), Arc::clone(&kills)),
            limits(100, 50, 1_000, 20_000),
            || {},
        );
        let start = Instant::now();
        let mut stream = supervisor.start("一", Style::Polite);
        assert_code(&mut stream, tonic::Code::DeadlineExceeded);
        wait_for(&kills, 1);
        assert!(start.elapsed() >= Duration::from_secs(1));
    }

    #[test]
    fn a_child_that_exits_or_cannot_load_fails_the_request() {
        let failures = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&failures);
        let script = |request| match request {
            Request::Rewrite { id: 1, .. } => None,
            Request::Rewrite { id, .. } => Some(vec![Reply::Failed {
                id,
                error: Failure::Load,
            }]),
            Request::Cancel { .. } => Some(Vec::new()),
        };
        let supervisor = Supervisor::new(fake(script, Arc::default()), LONG_LIMITS, move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        let mut exited = supervisor.start("一", Style::Polite);
        assert_eq!(
            next(&mut exited).unwrap().unwrap_err().code(),
            tonic::Code::Unavailable
        );
        let mut unloaded = supervisor.start("二", Style::Polite);
        assert_eq!(
            next(&mut unloaded).unwrap().unwrap_err().code(),
            tonic::Code::Internal
        );
        wait_for(&failures, 1);
    }
}
