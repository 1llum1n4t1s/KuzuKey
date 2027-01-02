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

const CONNECT_TIMEOUT: Duration = Duration::from_millis(300);
const RETRY_INTERVAL: Duration = Duration::from_secs(2);
const SERVER_TIMEOUT: Duration = Duration::from_secs(3);
const UI_TIMEOUT: Duration = Duration::from_secs(1);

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wait {
    Short,
    Long,
}

#[derive(Clone, Copy)]
enum Limit {
    Marking(Duration),
    Passing(Duration),
}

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
    pub learned: Vec<bool>,
    pub readings: Vec<String>,
    pub notes: Vec<String>,
    pub after_cursor: String,
    pub input: String,
    pub prediction_count: usize,
}

impl Candidates {
    pub fn live_index(&self) -> usize {
        if self.prediction_count < self.texts.len() {
            self.prediction_count
        } else {
            0
        }
    }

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

    pub fn list_id(&self) -> u32 {
        let mut hasher = std::hash::DefaultHasher::new();
        std::hash::Hash::hash(&self.texts, &mut hasher);
        std::hash::Hasher::finish(&hasher) as u32
    }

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

pub fn is_disconnected(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause.is::<tonic::transport::Error>()
            || cause.downcast_ref::<tonic::Status>().is_some_and(|status| {
                status.code() == tonic::Code::Unavailable && status.source().is_some()
            })
    })
}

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

    pub fn set_candidates(
        &mut self,
        candidates: &Candidates,
        forget: Option<shared::proto::CandidateChoice>,
    ) -> anyhow::Result<()> {
        self.send_candidates(candidates, None, None, forget)
    }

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

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use hyper_util::rt::TokioIo;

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
