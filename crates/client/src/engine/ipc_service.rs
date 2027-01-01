use anyhow::Result;
use shared::pipe::connect;
use shared::proto::{
    kuzukey_service_client::KuzukeyServiceClient, window_service_client::WindowServiceClient,
};
use std::{
    error::Error as _,
    future::Future,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tonic::transport::Endpoint;
use tower::service_fn;

use super::{rewrite, settings, state::IMEState};

/// server と ui の両方につなぐのを待つ時間
const CONNECT_TIMEOUT: Duration = Duration::from_millis(300);
/// つながらなかったときに、次に試すまでの時間
const RETRY_INTERVAL: Duration = Duration::from_secs(2);
/// server の応答を待つ時間。呼び出したアプリの画面を止め続けないために区切る
const SERVER_TIMEOUT: Duration = Duration::from_secs(3);
/// ui の応答を待つ時間。ui は受け取ってすぐ返すので、server より短くする
const UI_TIMEOUT: Duration = Duration::from_secs(1);

/// 応答を待つ時間が切れたことの印。
#[derive(Debug)]
pub struct TimedOut;

impl std::fmt::Display for TimedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("timed out waiting for the response")
    }
}

impl std::error::Error for TimedOut {}

pub fn is_timeout(error: &anyhow::Error) -> bool {
    error.downcast_ref::<TimedOut>().is_some()
}

/// 送り直しで、応答を待つ長さ。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wait {
    /// 打鍵の途中や、打っていない間。アプリを長く止めない
    Short,
    /// 確定や変換のキー
    Long,
}

/// 待つ時間と、切れたときに相手を固まったとみなすか。
#[derive(Clone, Copy)]
enum Limit {
    /// 切れたら印を付ける。この接続の同じ相手への呼び出しは、以後は待たない
    Marking(Duration),
    /// もともと短く区切る呼び出し。遅いだけのことがあるので、印を付けない
    Passing(Duration),
}

/// RPC を `limit` まで待つ。相手に印（`stuck`）があれば、待たずに期限切れにする。
/// 1 打鍵の呼び出しが重なっても、アプリの画面を止める時間が足し合わさらないように。
fn within<T>(
    runtime: &tokio::runtime::Runtime,
    stuck: &AtomicBool,
    limit: Limit,
    rpc: impl Future<Output = std::result::Result<tonic::Response<T>, tonic::Status>>,
) -> Result<T> {
    if stuck.load(Ordering::Relaxed) {
        return Err(TimedOut.into());
    }
    let (Limit::Marking(duration) | Limit::Passing(duration)) = limit;
    match runtime.block_on(async { tokio::time::timeout(duration, rpc).await }) {
        Ok(response) => Ok(response?.into_inner()),
        Err(_) => {
            if matches!(limit, Limit::Marking(_)) {
                stuck.store(true, Ordering::Relaxed);
            }
            Err(TimedOut.into())
        }
    }
}

/// CPU が混んでいても、応答を受け取るスレッドが待たされないようにする。受け取るだけで、計算はしない。
fn raise_thread() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };
    if let Err(error) = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) } {
        tracing::debug!("Failed to raise the thread priority: {error:?}");
    }
}

#[derive(Debug, Clone)]
pub struct IPCService {
    kuzukey_client: KuzukeyServiceClient<tonic::transport::channel::Channel>,
    window_client: WindowServiceClient<tonic::transport::channel::Channel>,
    runtime: Arc<tokio::runtime::Runtime>,
    server_stuck: Arc<AtomicBool>,
    ui_stuck: Arc<AtomicBool>,
}

#[derive(Debug, Clone, Default)]
pub struct Candidates {
    pub texts: Vec<String>,
    pub sub_texts: Vec<String>,
    pub hiragana: String,
    pub corresponding_count: Vec<i32>,
    /// 学習で覚えた語を含むか（texts と同じ順）
    pub learned: Vec<bool>,
    /// 各候補が表す読み（texts と同じ順。ひらがな。分からなければ空）
    pub readings: Vec<String>,
    /// 校正支援が足した候補の説明（texts と同じ順。無ければ空）
    pub notes: Vec<String>,
    /// カーソルより後の読み。空ならカーソルは末尾
    pub after_cursor: String,
    /// 打った文字
    pub input: String,
    /// 先頭の何件が予測か
    pub prediction_count: usize,
}

impl Candidates {
    /// 入力中に表示する候補（予測のすぐ後）の位置。予測しか無ければ 0。
    pub fn live_index(&self) -> usize {
        if self.prediction_count < self.texts.len() {
            self.prediction_count
        } else {
            0
        }
    }

    /// `index` 番目を外す。
    pub fn remove(&mut self, index: usize) {
        fn drop_at<T>(items: &mut Vec<T>, index: usize) {
            if index < items.len() {
                items.remove(index);
            }
        }
        drop_at(&mut self.texts, index);
        drop_at(&mut self.sub_texts, index);
        drop_at(&mut self.corresponding_count, index);
        drop_at(&mut self.learned, index);
        drop_at(&mut self.readings, index);
        drop_at(&mut self.notes, index);
        if index < self.prediction_count {
            self.prediction_count -= 1;
        }
    }

    /// 一覧の内容を表す番号。ui が知らせる×が、今の一覧のものかを確かめる。
    pub fn list_id(&self) -> u32 {
        let mut hasher = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&self.texts, &mut hasher);
        std::hash::Hasher::finish(&hasher) as u32
    }

    /// 文節変換の応答の候補へ詰め替える（先頭の候補以外に続きは無い）。
    pub fn set_clause_candidates(
        &mut self,
        texts: Vec<String>,
        learned: Vec<bool>,
        notes: Vec<String>,
        reading: &str,
    ) {
        self.sub_texts = vec![String::new(); texts.len()];
        self.corresponding_count = vec![0; texts.len()];
        self.readings = vec![reading.to_string(); texts.len()];
        self.learned = learned;
        self.notes = notes;
        self.texts = texts;
        self.prediction_count = 0;
    }
}

pub fn candidates_from(
    composing_text: Option<shared::proto::ComposingText>,
) -> anyhow::Result<Candidates> {
    let Some(composing_text) = composing_text else {
        anyhow::bail!("composing_text is None");
    };
    let suggestions = &composing_text.suggestions;
    Ok(Candidates {
        texts: suggestions.iter().map(|s| s.text.clone()).collect(),
        sub_texts: suggestions.iter().map(|s| s.subtext.clone()).collect(),
        corresponding_count: suggestions.iter().map(|s| s.corresponding_count).collect(),
        learned: suggestions.iter().map(|s| s.learned).collect(),
        readings: suggestions.iter().map(|s| s.reading.clone()).collect(),
        notes: suggestions.iter().map(|s| s.note.clone()).collect(),
        hiragana: composing_text.hiragana,
        after_cursor: composing_text.after_cursor,
        input: composing_text.input,
        prediction_count: usize::try_from(composing_text.prediction_count).unwrap_or(0),
    })
}

/// RPC の失敗が、server・ui とのつながりが切れたことによるものか。
///
/// つながりの失敗は、`Status` の `source` に tonic の通信のエラー（`transport::Error`）を持つ。
/// つながっている間に切れたときは `Unknown`、つなぎ直しに失敗したときは `Unavailable` で返る。
/// server が返したエラー（`source` が無い `Status`）や、こちらの待ち時間切れは、アプリケーションの失敗なので含めない。
pub fn is_disconnected(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause.is::<tonic::transport::Error>()
            || cause.downcast_ref::<tonic::Status>().is_some_and(|status| {
                status.code() == tonic::Code::Unavailable && status.source().is_some()
            })
    })
}

/// つながらなかった理由が、遅いだけか、動いていないかを残す。
fn note_failed_connection(error: &anyhow::Error) {
    if let Ok(mut state) = IMEState::get() {
        if is_timeout(error) {
            state.mark_slow(Instant::now());
        } else {
            state.slow = None;
        }
    }
}

impl IPCService {
    pub fn new() -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .on_thread_start(raise_thread)
            .enable_all()
            .build()?;

        let server = Endpoint::try_from("http://[::]:50051")?;
        let ui = Endpoint::try_from("http://[::]:50052")?;
        let (server_channel, ui_channel) = runtime
            .block_on(async {
                tokio::time::timeout(CONNECT_TIMEOUT, async {
                    let server = server
                        .connect_with_connector(service_fn(|_| connect(shared::pipe::SERVER)))
                        .await?;
                    let ui = ui
                        .connect_with_connector(service_fn(|_| connect(shared::pipe::UI)))
                        .await?;
                    Ok::<_, tonic::transport::Error>((server, ui))
                })
                .await
            })
            .map_err(|_| TimedOut)??;

        let kuzukey_client = KuzukeyServiceClient::new(server_channel);
        let window_client = WindowServiceClient::new(ui_channel);
        tracing::debug!("Connected to server: {:?}", kuzukey_client);

        Ok(Self {
            kuzukey_client,
            window_client,
            runtime: Arc::new(runtime),
            server_stuck: Arc::default(),
            ui_stuck: Arc::default(),
        })
    }

    /// つないであれば複製を返す。まだなら、前の試行から時間が経ったときだけつなぎ直す。
    pub fn connected() -> Option<Self> {
        let stored = {
            let mut state = IMEState::get().ok()?;
            let stored = state.ipc_service.clone();
            if stored.is_some() && state.initial_mode_applied {
                return stored;
            }
            if stored.is_none() && !state.retry.begin(Instant::now(), RETRY_INTERVAL) {
                return None;
            }
            stored
        };
        if let Some(mut ipc_service) = stored {
            let config = settings::get(&mut ipc_service);
            if let Ok(mut state) = IMEState::get() {
                state.apply_initial_mode(&config);
            }
            return Some(ipc_service);
        }
        match Self::new() {
            Ok(ipc_service) => ipc_service.keep(false),
            Err(error) => {
                tracing::debug!("Failed to connect to the server: {error:?}");
                note_failed_connection(&error);
                None
            }
        }
    }

    /// 間隔に関係なくつなぎ直す（Activate 用）。失敗したら、今の接続を残す。
    pub fn reconnect() {
        if let Ok(mut state) = IMEState::get() {
            state.retry.reset();
            state.retry.begin(Instant::now(), RETRY_INTERVAL);
        }
        match Self::new() {
            Ok(ipc_service) => {
                ipc_service.keep(true);
            }
            Err(error) => {
                tracing::error!("Failed to initialize IPC service: {error:?}");
                note_failed_connection(&error);
            }
        }
    }

    /// 期限切れの印が無い接続にする。印があるか、接続が無ければ、つなぎ直す。
    pub fn ensure_responsive() -> bool {
        let usable = || {
            IMEState::get().is_ok_and(|state| {
                state
                    .ipc_service
                    .as_ref()
                    .is_some_and(|service| !service.is_stuck())
            })
        };
        if usable() {
            return true;
        }
        Self::reconnect();
        usable()
    }

    /// 保存した接続を捨てる。次のキーからは、`connected()` の間隔でつなぎ直す（その間のキーはアプリに通す）。
    pub fn discard() {
        let previous = {
            let Ok(mut state) = IMEState::get() else {
                return;
            };
            state.retry.reset();
            state.retry.begin(Instant::now(), RETRY_INTERVAL);
            state.ipc_service.take()
        };
        drop(previous);
    }

    pub(super) fn is_stuck(&self) -> bool {
        self.server_stuck.load(Ordering::Relaxed) || self.ui_stuck.load(Ordering::Relaxed)
    }

    /// 期限切れの印が付いた接続を捨てる。入力していないときにだけ呼ぶ。
    pub fn discard_if_stuck() {
        let stuck = IMEState::get()
            .is_ok_and(|state| state.ipc_service.as_ref().is_some_and(Self::is_stuck));
        if stuck {
            if let Ok(mut state) = IMEState::get() {
                state.mark_slow(Instant::now());
            }
            Self::discard();
        }
    }

    /// つないだ直後の処理をして保存し、使う接続を返す。
    /// `replace` でなければ、別のスレッドが先につないだものを残す。
    fn keep(mut self, replace: bool) -> Option<Self> {
        let config = settings::get(&mut self);
        let previous = {
            let mut state = IMEState::get().ok()?;
            state.apply_initial_mode(&config);
            match &state.ipc_service {
                Some(existing) if !replace => return Some(existing.clone()),
                _ => state.ipc_service.replace(self.clone()),
            }
        };
        drop(previous);
        Some(self)
    }
}

impl IPCService {
    /// 前の入力を捨てさせる。遅れている要求を全部終えてから応答するので、追い付いたかの確かめを兼ねる。
    pub fn catch_up(&mut self, wait: Wait) -> anyhow::Result<()> {
        let limit = match wait {
            Wait::Short => Limit::Passing(CONNECT_TIMEOUT),
            Wait::Long => Limit::Marking(SERVER_TIMEOUT),
        };
        within(
            &self.runtime,
            &self.server_stuck,
            limit,
            self.kuzukey_client.clear_text(tonic::Request::new(
                shared::proto::ClearTextRequest::default(),
            )),
        )?;
        Ok(())
    }

    #[tracing::instrument]
    pub fn append_text(&mut self, text: String) -> anyhow::Result<Candidates> {
        let request = tonic::Request::new(shared::proto::AppendTextRequest {
            text_to_append: text,
        });

        let response = within(
            &self.runtime,
            &self.server_stuck,
            Limit::Marking(SERVER_TIMEOUT),
            self.kuzukey_client.append_text(request),
        )?;
        candidates_from(response.composing_text)
    }

    /// 言い換えを頼む。受信は runtime の上で行い、`inbox` に積んで `notify` を呼ぶ。
    /// タスクに `IPCService` は持たせない（中の runtime を、その runtime の中で捨てると panic する）。
    pub fn rewrite(
        &self,
        text: String,
        style: shared::proto::RewriteStyle,
        inbox: rewrite::Inbox,
        generation: u64,
        notify: impl Fn() + Send + Sync + 'static,
    ) -> tokio::task::AbortHandle {
        let mut client = self.kuzukey_client.clone();
        let open = async move {
            let request = tonic::Request::new(shared::proto::RewriteRequest {
                text,
                style: style.into(),
            });
            client
                .rewrite(request)
                .await
                .map(tonic::Response::into_inner)
                .map_err(drop)
        };
        self.runtime
            .spawn(rewrite::receive(
                open,
                inbox,
                generation,
                rewrite::DEADLINE,
                notify,
            ))
            .abort_handle()
    }

    /// server から、client が使う設定（ライブ変換を使うか、`keys` の JSON）を受け取る。
    pub fn get_client_config(&mut self) -> anyhow::Result<shared::proto::GetClientConfigResponse> {
        let request = tonic::Request::new(shared::proto::GetClientConfigRequest {
            app: super::settings::app_name(),
        });
        within(
            &self.runtime,
            &self.server_stuck,
            Limit::Passing(Duration::from_millis(300)),
            self.kuzukey_client.get_client_config(request),
        )
    }

    /// server に設定アプリを開かせる。古い server は知らないので失敗する。
    pub fn open_settings(
        &mut self,
        page: shared::proto::open_settings_request::Page,
    ) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::OpenSettingsRequest { page: page.into() });
        within(
            &self.runtime,
            &self.server_stuck,
            Limit::Passing(Duration::from_secs(1)),
            self.kuzukey_client.open_settings(request),
        )?;
        Ok(())
    }

    #[tracing::instrument]
    pub fn remove_text(&mut self) -> anyhow::Result<Candidates> {
        let request = tonic::Request::new(shared::proto::RemoveTextRequest {});
        let response = within(
            &self.runtime,
            &self.server_stuck,
            Limit::Marking(SERVER_TIMEOUT),
            self.kuzukey_client.remove_text(request),
        )?;
        candidates_from(response.composing_text)
    }

    #[tracing::instrument]
    pub fn move_cursor(&mut self, offset: i32) -> anyhow::Result<Candidates> {
        let request = tonic::Request::new(shared::proto::MoveCursorRequest { offset });
        let response = within(
            &self.runtime,
            &self.server_stuck,
            Limit::Marking(SERVER_TIMEOUT),
            self.kuzukey_client.move_cursor(request),
        )?;
        candidates_from(response.composing_text)
    }

    #[tracing::instrument]
    pub fn edit_clauses(
        &mut self,
        action: shared::proto::edit_clauses_request::Action,
        value: i32,
        text: String,
    ) -> anyhow::Result<shared::proto::EditClausesResponse> {
        let request = tonic::Request::new(shared::proto::EditClausesRequest {
            action: action.into(),
            value,
            text,
        });
        let response = within(
            &self.runtime,
            &self.server_stuck,
            Limit::Marking(SERVER_TIMEOUT),
            self.kuzukey_client.edit_clauses(request),
        )?;
        Ok(response)
    }

    /// 確定済みの文字列を文節変換し直す。古い server は知らないので失敗する。
    /// `text` は文書の本文なので、記録（`instrument`）しない
    pub fn reconvert(
        &mut self,
        text: String,
    ) -> anyhow::Result<shared::proto::EditClausesResponse> {
        let request = tonic::Request::new(shared::proto::ReconvertRequest { text });
        within(
            &self.runtime,
            &self.server_stuck,
            Limit::Marking(SERVER_TIMEOUT),
            self.kuzukey_client.reconvert(request),
        )
    }

    /// 候補一覧の `index` 番目（文字列が `text`）の、学習で覚えた語を忘れる。
    #[tracing::instrument]
    pub fn forget_candidate(
        &mut self,
        index: i32,
        text: String,
    ) -> anyhow::Result<shared::proto::ForgetCandidateResponse> {
        let request = tonic::Request::new(shared::proto::ForgetCandidateRequest {
            index,
            text,
            remove: true,
        });
        within(
            &self.runtime,
            &self.server_stuck,
            Limit::Marking(SERVER_TIMEOUT),
            self.kuzukey_client.forget_candidate(request),
        )
    }

    #[tracing::instrument]
    /// `unknown_text` は、候補に無い文字列を確定したとき（`committed_text` は空）だけ真にする。
    pub fn clear_text(
        &mut self,
        committed_text: String,
        index: i32,
        unknown_text: bool,
    ) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::ClearTextRequest {
            committed_text,
            committed_index: index,
            unknown_text,
        });
        let _response = within(
            &self.runtime,
            &self.server_stuck,
            Limit::Marking(SERVER_TIMEOUT),
            self.kuzukey_client.clear_text(request),
        )?;

        Ok(())
    }

    #[tracing::instrument]
    pub fn shrink_text(
        &mut self,
        offset: i32,
        committed_text: String,
        index: i32,
    ) -> anyhow::Result<Candidates> {
        let request = tonic::Request::new(shared::proto::ShrinkTextRequest {
            offset,
            committed_text,
            committed_index: index,
        });
        let response = within(
            &self.runtime,
            &self.server_stuck,
            Limit::Marking(SERVER_TIMEOUT),
            self.kuzukey_client.shrink_text(request),
        )?;
        candidates_from(response.composing_text)
    }

    pub fn set_context(
        &mut self,
        context: String,
        right_context: String,
        private_input: bool,
    ) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::SetContextRequest {
            context,
            right_context,
            predictions: true,
            private_input,
        });
        let _response = within(
            &self.runtime,
            &self.server_stuck,
            Limit::Marking(SERVER_TIMEOUT),
            self.kuzukey_client.set_context(request),
        )?;

        Ok(())
    }
}

impl IPCService {
    #[tracing::instrument]
    pub fn show_window(&mut self) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::EmptyResponse {});
        within(
            &self.runtime,
            &self.ui_stuck,
            Limit::Marking(UI_TIMEOUT),
            self.window_client.show_window(request),
        )?;

        Ok(())
    }

    #[tracing::instrument]
    pub fn hide_window(&mut self) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::EmptyResponse {});
        within(
            &self.runtime,
            &self.ui_stuck,
            Limit::Marking(UI_TIMEOUT),
            self.window_client.hide_window(request),
        )?;

        Ok(())
    }

    #[tracing::instrument]
    pub fn set_window_position(
        &mut self,
        top: i32,
        left: i32,
        bottom: i32,
        right: i32,
        above: bool,
    ) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::SetPositionRequest {
            position: Some(shared::proto::WindowPosition {
                top,
                left,
                bottom,
                right,
            }),
            above,
        });
        within(
            &self.runtime,
            &self.ui_stuck,
            Limit::Marking(UI_TIMEOUT),
            self.window_client.set_window_position(request),
        )?;

        Ok(())
    }

    /// `forget` は、×を押したことを知らせてもらう先。
    pub fn set_candidates(
        &mut self,
        candidates: &Candidates,
        forget: Option<shared::proto::CandidateChoice>,
    ) -> anyhow::Result<()> {
        self.send_candidates(candidates, None, None, forget)
    }

    /// `choice` があれば、候補をクリックで選べる一覧にする（言い換え）。`detail` は一覧の横の箱。
    #[tracing::instrument(skip_all)]
    pub fn set_choosable_candidates(
        &mut self,
        candidates: &Candidates,
        choice: Option<shared::proto::CandidateChoice>,
        detail: Option<shared::proto::CandidateDetail>,
    ) -> anyhow::Result<()> {
        self.send_candidates(candidates, choice, detail, None)
    }

    fn send_candidates(
        &mut self,
        candidates: &Candidates,
        choice: Option<shared::proto::CandidateChoice>,
        detail: Option<shared::proto::CandidateDetail>,
        forget: Option<shared::proto::CandidateChoice>,
    ) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::SetCandidateRequest {
            candidates: candidates.texts.clone(),
            learned: candidates.learned.clone(),
            readings: candidates.readings.clone(),
            notes: candidates.notes.clone(),
            choice,
            detail,
            forget,
        });
        within(
            &self.runtime,
            &self.ui_stuck,
            Limit::Marking(UI_TIMEOUT),
            self.window_client.set_candidate(request),
        )?;

        Ok(())
    }

    pub fn clear_candidates(&mut self) -> anyhow::Result<()> {
        self.set_candidates(&Candidates::default(), None)
    }

    pub fn set_selection(&mut self, index: i32) -> anyhow::Result<()> {
        self.set_selection_view(index, false)
    }

    /// `expanded` なら、候補一覧を横に広げて出す。
    #[tracing::instrument]
    pub fn set_selection_view(&mut self, index: i32, expanded: bool) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::SetSelectionRequest { index, expanded });
        within(
            &self.runtime,
            &self.ui_stuck,
            Limit::Marking(UI_TIMEOUT),
            self.window_client.set_selection(request),
        )?;

        Ok(())
    }

    #[tracing::instrument]
    pub fn set_input_mode(&mut self, mode: &str) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::SetInputModeRequest {
            mode: mode.to_string(),
        });
        within(
            &self.runtime,
            &self.ui_stuck,
            Limit::Marking(UI_TIMEOUT),
            self.window_client.set_input_mode(request),
        )?;

        Ok(())
    }
}

/// 接続が無いまま入力を捨てた後に、ui に残る候補ウィンドウを閉じる。ui のパイプにだけつなぐ。
/// 接続と呼び出しを合わせて `CONNECT_TIMEOUT` まで待つ。
pub fn close_candidate_window() -> Result<()> {
    close_window_on(shared::pipe::UI.to_string())
}

fn close_window_on(pipe: String) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let ui = Endpoint::try_from("http://[::]:50052")?;
    let close = async {
        let channel = ui
            .connect_with_connector(service_fn(move |_| {
                let pipe = pipe.clone();
                async move { connect(&pipe).await }
            }))
            .await?;
        let mut client = WindowServiceClient::new(channel);
        client.hide_window(shared::proto::EmptyResponse {}).await?;
        client
            .set_candidate(shared::proto::SetCandidateRequest::default())
            .await?;
        anyhow::Ok(())
    };
    runtime
        .block_on(async { tokio::time::timeout(CONNECT_TIMEOUT, close).await })
        .map_err(|_| TimedOut)?
}

/// 接続が切れたときの RPC の失敗を、実際の tonic の channel で作る（テスト用）。
#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use hyper_util::rt::TokioIo;

    /// server も ui も応答しない接続。戻り値の 2 つ目は相手側で、閉じないように持ち続ける。
    pub fn silent_service() -> (IPCService, [tokio::io::DuplexStream; 2]) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let channel = || {
            let (client, peer) = tokio::io::duplex(1024);
            let mut client = Some(client);
            let channel = runtime.block_on(async {
                let endpoint = Endpoint::try_from("http://[::]:50051").expect("endpoint");
                endpoint.connect_with_connector_lazy(service_fn(move |_| {
                    let io = client.take().map(TokioIo::new);
                    async move {
                        io.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))
                    }
                }))
            });
            (channel, peer)
        };
        let (server_channel, server) = channel();
        let (ui_channel, ui) = channel();
        let service = IPCService {
            kuzukey_client: KuzukeyServiceClient::new(server_channel),
            window_client: WindowServiceClient::new(ui_channel),
            runtime: Arc::new(runtime),
            server_stuck: Arc::default(),
            ui_stuck: Arc::default(),
        };
        (service, [server, ui])
    }

    /// `connector_fails` なら、つなぎ直しに失敗する（パイプが無い）。
    /// そうでなければ、つながった相手がすぐに閉じる（server が終了した）。
    pub fn lost_connection(connector_fails: bool) -> anyhow::Error {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let endpoint = Endpoint::try_from("http://[::]:50051").expect("endpoint");
            let channel = endpoint.connect_with_connector_lazy(service_fn(move |_| async move {
                if connector_fails {
                    return Err(std::io::Error::from(std::io::ErrorKind::NotFound));
                }
                let (client, server) = tokio::io::duplex(1024);
                drop(server);
                Ok(TokioIo::new(client))
            }));
            let mut client = KuzukeyServiceClient::new(channel);
            let request = tonic::Request::new(shared::proto::ClearTextRequest {
                committed_text: String::new(),
                committed_index: 0,
                unknown_text: false,
            });
            let error = client.clear_text(request).await.expect_err("fails");
            anyhow::Error::from(error)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{lost_connection, silent_service};
    use super::*;

    #[test]
    fn a_silent_peer_stops_a_key_only_once() {
        let (mut service, _peers) = silent_service();
        let started = Instant::now();
        assert!(service.get_client_config().is_err());
        assert!(!service.is_stuck());

        let errors = [
            service.set_context(String::new(), String::new(), false),
            service.clear_text(String::new(), 0, false),
            service.append_text("a".to_string()).map(drop),
            service.hide_window(),
            service.clear_candidates(),
        ];
        let elapsed = started.elapsed();

        for error in errors {
            let error = error.expect_err("times out");
            assert!(is_timeout(&error), "{error:?}");
            assert!(!is_disconnected(&error));
        }
        assert!(service.is_stuck());
        assert!(elapsed >= SERVER_TIMEOUT + UI_TIMEOUT, "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(9), "{elapsed:?}");
    }

    #[test]
    fn a_short_catch_up_keeps_the_connection() {
        let (mut service, _peers) = silent_service();
        let started = Instant::now();
        let error = service.catch_up(Wait::Short).expect_err("times out");
        assert!(is_timeout(&error), "{error:?}");
        assert!(!service.is_stuck());
        assert!(started.elapsed() < Duration::from_secs(2));

        assert!(service.catch_up(Wait::Long).is_err());
        assert!(service.is_stuck());
    }

    #[test]
    fn closing_the_candidate_window_without_a_connection_does_not_block() {
        use tokio::{io::AsyncReadExt as _, net::windows::named_pipe::ServerOptions};

        let missing = format!("kuzukey_test_no_ui_{}", std::process::id());
        let error = close_window_on(missing).expect_err("no ui");
        assert!(!is_timeout(&error), "{error:?}");

        let silent = format!("kuzukey_test_silent_ui_{}", std::process::id());
        let session = shared::pipe::session_id().expect("session");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let mut server = runtime.block_on(async {
            ServerOptions::new()
                .create(shared::pipe::path(&silent, session))
                .expect("pipe")
        });
        let started = Instant::now();
        let error = close_window_on(silent).expect_err("times out");
        assert!(is_timeout(&error), "{error:?}");
        let elapsed = started.elapsed();
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
        let mut preface = [0; 3];
        runtime.block_on(async {
            server.connect().await.expect("connected");
            server.read_exact(&mut preface).await.expect("read");
        });
        assert_eq!(&preface, b"PRI");
    }

    #[test]
    fn a_lost_connection_is_disconnected() {
        assert!(is_disconnected(&lost_connection(false)));
        assert!(is_disconnected(&lost_connection(true)));
        assert!(is_disconnected(
            &lost_connection(false).context("clear the text")
        ));
    }

    #[test]
    fn errors_that_are_not_a_lost_connection_keep_the_connection() {
        for status in [
            tonic::Status::internal("server error"),
            tonic::Status::unavailable("server says so"),
            tonic::Status::unknown("unknown"),
            tonic::Status::invalid_argument("bad"),
        ] {
            assert!(!is_disconnected(&anyhow::Error::from(status)));
        }
        assert!(!is_disconnected(&anyhow::anyhow!("composing_text is None")));
    }
}
