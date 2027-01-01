//! gRPC のサービス。変換は時間がかかるので、`spawn_blocking` の中で行う。

use std::future::Future as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::task::Poll;
use std::time::Duration;

use shared::pipe::Caller;
use shared::proto::edit_clauses_request::Action;
use shared::proto::kuzukey_service_server::KuzukeyService;
use shared::proto::{
    AppendTextRequest, AppendTextResponse, ClearTextRequest, ClearTextResponse, EditClausesRequest,
    EditClausesResponse, ForgetCandidateRequest, ForgetCandidateResponse, GetClientConfigRequest,
    GetClientConfigResponse, MoveCursorRequest, MoveCursorResponse, OpenSettingsRequest,
    OpenSettingsResponse, ReconvertRequest, RemoveTextRequest, RemoveTextResponse,
    SetContextRequest, SetContextResponse, ShrinkTextRequest, ShrinkTextResponse,
    UpdateConfigRequest, UpdateConfigResponse,
};
use shared::proto::{GetRewriteStatusRequest, GetRewriteStatusResponse, RewriteRequest};
use tonic::{Request, Response, Status};

use crate::engine::Engine;
use crate::neural_model::NeuralModel;
use crate::rewrite::{RewriteStream, Rewriter};

/// 確定してから、学習をファイルに書くまでの時間。続けて確定する間は、まとめて 1 回で書く
const SAVE_DELAY: Duration = Duration::from_secs(5);

/// 予測の温めで、1 字の読みの間に空ける時間
const WARM_PAUSE: Duration = Duration::from_millis(5);

pub struct MyKuzukeyService {
    engine: Arc<Mutex<Engine>>,
    order: Arc<tokio::sync::Mutex<()>>,
    settings_file: Option<PathBuf>,
    /// 学習を全部消すことを許す exe
    settings_app: Option<PathBuf>,
    context_at_start: Arc<AtomicBool>,
    dictionary_sync: OnceLock<Arc<crate::dictionary_sync::Waker>>,
    rewriter: OnceLock<Arc<Rewriter>>,
    neural_model: OnceLock<NeuralModel>,
}

/// エンジンが panic して poison になっていたら、入力中の状態を捨てて使い続ける。
fn lock(engine: &Mutex<Engine>) -> MutexGuard<'_, Engine> {
    engine.lock().unwrap_or_else(|poisoned| {
        let mut guard = poisoned.into_inner();
        guard.reset_after_panic();
        engine.clear_poison();
        guard
    })
}

impl MyKuzukeyService {
    pub fn new(engine: Engine) -> Self {
        Self {
            settings_file: engine.settings_file(),
            settings_app: crate::settings_app::path().ok(),
            context_at_start: Arc::new(AtomicBool::new(!engine.uses_zenzai())),
            engine: Arc::new(Mutex::new(engine)),
            order: Arc::default(),
            dictionary_sync: OnceLock::new(),
            rewriter: OnceLock::new(),
            neural_model: OnceLock::new(),
        }
    }

    /// 言い換えのモデルの取得を受け持つ（2 回目以降は何もしない）。
    pub fn start_rewrite(&self) {
        self.rewriter
            .get_or_init(|| Arc::new(Rewriter::start(self.settings_file.clone())));
    }

    /// ニューラル変換のモデルの取得を受け持つ（2 回目以降は何もしない）。
    pub fn start_neural_model(&self) {
        self.neural_model.get_or_init(|| {
            let engine = Arc::clone(&self.engine);
            let context_at_start = Arc::clone(&self.context_at_start);
            NeuralModel::start(self.settings_file.clone(), move || {
                // 読み込みの間、変換を待たせない
                #[cfg(feature = "zenzai")]
                if let Some(directory) = crate::neural_model::directory() {
                    crate::sentence_model::refresh(&directory);
                }
                {
                    let mut engine = lock(&engine);
                    engine.use_arrived_model();
                    context_at_start.store(!engine.uses_zenzai(), Ordering::Relaxed);
                }
                #[cfg(feature = "zenzai")]
                let loaded = crate::neural_model::directory()
                    .is_some_and(|directory| crate::sentence_model::wait(&directory));
                #[cfg(not(feature = "zenzai"))]
                let loaded = true;
                loaded
            })
        });
    }

    /// ユーザー辞書の同期のスレッドを始める（2 回目以降は何もしない）。同期は変換用のロックの外で動き、
    /// 回ごとにロックを取って、辞書が変わっていれば読み直し、読めなかった設定と辞書も読み直す。
    pub fn start_dictionary_sync(&self) {
        self.dictionary_sync.get_or_init(|| {
            let engine = Arc::clone(&self.engine);
            let context_at_start = Arc::clone(&self.context_at_start);
            crate::dictionary_sync::spawn(self.settings_file.clone(), move |dictionary_changed| {
                let mut engine = lock(&engine);
                engine.refresh_unread(dictionary_changed);
                context_at_start.store(!engine.uses_zenzai(), Ordering::Relaxed);
            })
        });
    }

    /// 設定アプリとみなす exe を差し替える（テスト用）。
    #[must_use]
    pub fn with_settings_app(mut self, exe: PathBuf) -> Self {
        self.settings_app = Some(exe);
        self
    }

    /// 設定と辞書を読み直させる。`reset_learning` なら、学習した入力履歴も消す。
    pub async fn apply_config(&self, reset_learning: bool) -> Result<(), Status> {
        if let Some(rewriter) = self.rewriter.get() {
            rewriter.config_changed();
        }
        if let Some(model) = self.neural_model.get() {
            model.config_changed();
        }
        let context_at_start = Arc::clone(&self.context_at_start);
        self.run(move |engine| {
            engine.load_config();
            context_at_start.store(!engine.uses_zenzai(), Ordering::Relaxed);
            if reset_learning {
                engine.reset_learning()
            } else {
                Ok(())
            }
        })
        .await?
        .map_err(|_| Status::internal("failed to reset the learning data"))?;
        if let Some(waker) = self.dictionary_sync.get() {
            waker.wake();
        }
        Ok(())
    }

    #[allow(clippy::result_large_err)]
    async fn run<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut Engine) -> T + Send + 'static,
    ) -> Result<T, Status> {
        let engine = Arc::clone(&self.engine);
        self.in_order(move || operation(&mut lock(&engine))).await
    }

    /// `work` を、呼ばれた順に 1 つずつ別のスレッドで行う。列に並んだ後は、要求の future が捨てられても行う
    /// （確定の学習を失わないため）。
    #[allow(clippy::result_large_err)]
    async fn in_order<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, Status> {
        let mut turn = Box::pin(Arc::clone(&self.order).lock_owned());
        let ready = std::future::poll_fn(|context| Poll::Ready(turn.as_mut().poll(context))).await;
        let task = tokio::spawn(async move {
            let turn = match ready {
                Poll::Ready(turn) => turn,
                Poll::Pending => turn.await,
            };
            tokio::task::spawn_blocking(move || {
                let _turn = turn;
                work()
            })
            .await
        });
        task.await
            .and_then(|result| result)
            .map_err(|error| Status::internal(format!("conversion failed: {error}")))
    }

    /// `run` の後、まだ書いていない学習があれば保存を予約する。予約まで同じスレッドで行うので、接続が切れて
    /// 要求の future が捨てられても保存される。
    #[allow(clippy::result_large_err)]
    async fn run_and_save<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut Engine) -> T + Send + 'static,
    ) -> Result<T, Status> {
        let engine = Arc::clone(&self.engine);
        let runtime = tokio::runtime::Handle::current();
        self.in_order(move || {
            let (result, save) = {
                let mut guard = lock(&engine);
                let result = operation(&mut guard);
                (result, guard.request_save())
            };
            if save {
                save_learning_later(&runtime, engine);
            }
            result
        })
        .await
    }

    /// 1 字の読みの辞書の予測を、要求を待たせないように 1 つずつ引いて覚えさせる。
    pub fn warm_predictions_later(&self) {
        let engine = Arc::clone(&self.engine);
        tokio::task::spawn_blocking(move || {
            for reading in 'ぁ'..='ゖ' {
                lock(&engine).warm_prediction(reading.encode_utf8(&mut [0; 4]));
                std::thread::sleep(WARM_PAUSE);
            }
        });
    }
}

/// 後で、学習をまとめて保存する。
fn save_learning_later(runtime: &tokio::runtime::Handle, engine: Arc<Mutex<Engine>>) {
    runtime.spawn(async move {
        tokio::time::sleep(SAVE_DELAY).await;
        let saved = tokio::task::spawn_blocking(move || lock(&engine).save_learning()).await;
        if let Err(error) = saved {
            shared::log_error!("Failed to save the learning data: {error}");
        }
    });
}

#[tonic::async_trait]
impl KuzukeyService for MyKuzukeyService {
    async fn append_text(
        &self,
        request: Request<AppendTextRequest>,
    ) -> Result<Response<AppendTextResponse>, Status> {
        let input = request.into_inner().text_to_append;
        let composing_text = self.run(move |engine| engine.append_text(&input)).await?;

        Ok(Response::new(AppendTextResponse {
            composing_text: Some(composing_text),
        }))
    }

    async fn remove_text(
        &self,
        _: Request<RemoveTextRequest>,
    ) -> Result<Response<RemoveTextResponse>, Status> {
        let composing_text = self.run(Engine::remove_text).await?;

        Ok(Response::new(RemoveTextResponse {
            composing_text: Some(composing_text),
        }))
    }

    async fn move_cursor(
        &self,
        request: Request<MoveCursorRequest>,
    ) -> Result<Response<MoveCursorResponse>, Status> {
        let offset = request.into_inner().offset;
        let composing_text = self.run(move |engine| engine.move_cursor(offset)).await?;

        Ok(Response::new(MoveCursorResponse {
            composing_text: Some(composing_text),
        }))
    }

    async fn clear_text(
        &self,
        request: Request<ClearTextRequest>,
    ) -> Result<Response<ClearTextResponse>, Status> {
        let ClearTextRequest {
            committed_text,
            committed_index,
            unknown_text,
        } = request.into_inner();
        self.run_and_save(move |engine| {
            if unknown_text {
                engine.forget_left();
            }
            engine.commit_text(&committed_text, committed_index);
        })
        .await?;
        Ok(Response::new(ClearTextResponse {}))
    }

    async fn shrink_text(
        &self,
        request: Request<ShrinkTextRequest>,
    ) -> Result<Response<ShrinkTextResponse>, Status> {
        let ShrinkTextRequest {
            offset,
            committed_text,
            committed_index,
        } = request.into_inner();
        let composing_text = self
            .run_and_save(move |engine| {
                engine.shrink_text(offset, &committed_text, committed_index)
            })
            .await?;

        Ok(Response::new(ShrinkTextResponse {
            composing_text: Some(composing_text),
        }))
    }

    async fn set_context(
        &self,
        request: Request<SetContextRequest>,
    ) -> Result<Response<SetContextResponse>, Status> {
        let SetContextRequest {
            context,
            right_context,
            predictions,
            private_input,
        } = request.into_inner();
        self.run(move |engine| {
            engine.set_client(predictions, private_input);
            engine.set_context(&context, &right_context);
        })
        .await?;
        Ok(Response::new(SetContextResponse {}))
    }

    async fn get_client_config(
        &self,
        request: Request<GetClientConfigRequest>,
    ) -> Result<Response<GetClientConfigResponse>, Status> {
        let settings_file = self.settings_file.clone();
        let app = request.into_inner().app;
        let settings = tokio::task::spawn_blocking(move || {
            crate::settings::client_settings(settings_file.as_deref(), &app)
        })
        .await
        .map_err(|error| Status::internal(format!("reading settings failed: {error}")))?
        .map_err(|error| Status::unavailable(format!("reading settings failed: {error}")))?;
        let rewrite = self.rewriter.get().is_some_and(|rewriter| rewriter.ready());
        Ok(Response::new(GetClientConfigResponse {
            live_conversion: settings.live_conversion,
            keys_json: settings.keys_json,
            context_at_start: self.context_at_start.load(Ordering::Relaxed),
            start_in_kana: settings.start_in_kana,
            rewrite,
            rewrite_button: rewrite && settings.rewrite_button,
            translate_to: settings.translate_to.into(),
            theme: settings.theme,
            font_family: settings.font_family,
            bold: settings.bold,
        }))
    }

    async fn update_config(
        &self,
        request: Request<UpdateConfigRequest>,
    ) -> Result<Response<UpdateConfigResponse>, Status> {
        let caller = request.extensions().get::<Option<Caller>>().copied();
        let reset_learning = request.into_inner().reset_learning;
        let allowed = || {
            caller
                .flatten()
                .zip(self.settings_app.as_deref())
                .is_some_and(|(caller, app)| crate::settings_app::is_caller(caller, app))
        };
        if reset_learning && !allowed() {
            return Err(Status::permission_denied(
                "only the settings app can reset the learning data",
            ));
        }
        self.apply_config(reset_learning).await?;
        Ok(Response::new(UpdateConfigResponse {}))
    }

    async fn edit_clauses(
        &self,
        request: Request<EditClausesRequest>,
    ) -> Result<Response<EditClausesResponse>, Status> {
        let request = request.into_inner();
        let (action, value) = (request.action(), request.value);
        let text = request.text;
        let response = self
            .run_and_save(move |engine| match action {
                Action::SetText => engine.set_clause_text(&text),
                Action::Insert => engine.insert_into_clause(&text),
                _ => engine.edit_clauses(action, value),
            })
            .await?;
        Ok(Response::new(response))
    }

    async fn reconvert(
        &self,
        request: Request<ReconvertRequest>,
    ) -> Result<Response<EditClausesResponse>, Status> {
        let text = request.into_inner().text;
        let engine = Arc::clone(&self.engine);
        let response = self
            .in_order(move || {
                let segments = crate::reading::analyze(&text).unwrap_or_default();
                lock(&engine).reconvert(&segments)
            })
            .await?;
        Ok(Response::new(response))
    }

    type RewriteStream = RewriteStream;

    async fn rewrite(
        &self,
        request: Request<RewriteRequest>,
    ) -> Result<Response<Self::RewriteStream>, Status> {
        let rewriter = self
            .rewriter
            .get()
            .ok_or_else(|| Status::failed_precondition("rewriting is not available"))?;
        Ok(Response::new(rewriter.rewrite(&request.into_inner())?))
    }

    async fn get_rewrite_status(
        &self,
        request: Request<GetRewriteStatusRequest>,
    ) -> Result<Response<GetRewriteStatusResponse>, Status> {
        let rewriter = self
            .rewriter
            .get()
            .ok_or_else(|| Status::unavailable("rewriting has not started"))?;
        Ok(Response::new(rewriter.status(request.into_inner().retry)))
    }

    async fn get_neural_model_status(
        &self,
        request: Request<GetRewriteStatusRequest>,
    ) -> Result<Response<GetRewriteStatusResponse>, Status> {
        let model = self
            .neural_model
            .get()
            .ok_or_else(|| Status::unavailable("the model download has not started"))?;
        Ok(Response::new(model.status(request.into_inner().retry)))
    }

    async fn forget_candidate(
        &self,
        request: Request<ForgetCandidateRequest>,
    ) -> Result<Response<ForgetCandidateResponse>, Status> {
        let request = request.into_inner();
        let (forgotten, learned, removed) = self
            .run_and_save(move |engine| {
                let (index, text) = (request.index, request.text.as_str());
                let forgotten = engine.forget_candidate(index, text);
                let learned = engine.learned_marks(index, text);
                if request.remove && matches!(forgotten, Ok(true)) {
                    if let Some((rest, removed)) = engine.remove_forgotten(index, text) {
                        return (forgotten, rest, removed);
                    }
                }
                (forgotten, learned, 0)
            })
            .await?;
        Ok(Response::new(ForgetCandidateResponse {
            forgotten: matches!(forgotten, Ok(true)),
            failed: forgotten.is_err(),
            learned,
            removed,
        }))
    }

    async fn open_settings(
        &self,
        request: Request<OpenSettingsRequest>,
    ) -> Result<Response<OpenSettingsResponse>, Status> {
        let page = request.into_inner().page();
        crate::settings_app::open(page)
            .map_err(|error| Status::internal(format!("opening settings failed: {error}")))?;
        Ok(Response::new(OpenSettingsResponse {}))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::engine::EnginePaths;

    fn service(settings_file: Option<PathBuf>) -> MyKuzukeyService {
        let storage = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary");
        let engine = Engine::new(EnginePaths {
            dictionary_directory: storage.join("azooKey_dictionary_storage/Dictionary"),
            emoji_dictionary_file: storage
                .join("azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E15.1.txt"),
            model_directory: settings_file
                .as_deref()
                .and_then(std::path::Path::parent)
                .map(|directory| directory.join("model"))
                .unwrap_or_default(),
            settings_file,
            history_file: None,
        })
        .unwrap();
        MyKuzukeyService::new(engine)
    }

    async fn context_at_start(service: &MyKuzukeyService) -> bool {
        service
            .get_client_config(Request::new(GetClientConfigRequest::default()))
            .await
            .unwrap()
            .into_inner()
            .context_at_start
    }

    #[tokio::test]
    async fn wants_context_only_at_the_start_until_the_model_arrives() {
        let directory =
            std::env::temp_dir().join(format!("kuzukey-arrival-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let settings = directory.join("settings.json");
        std::fs::write(&settings, r#"{"zenzai":{"enable":true}}"#).unwrap();
        let service = service(Some(settings));
        service
            .update_config(Request::new(UpdateConfigRequest::default()))
            .await
            .unwrap();
        assert!(context_at_start(&service).await);
        let uses = service.run(|engine| engine.uses_zenzai()).await.unwrap();
        assert!(!uses);

        std::fs::create_dir(directory.join("model")).unwrap();
        let uses = service
            .run(|engine| {
                engine.use_arrived_model();
                engine.uses_zenzai()
            })
            .await
            .unwrap();
        assert_eq!(
            uses,
            cfg!(feature = "zenzai") && shared::cpu_supports_zenzai()
        );
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[tokio::test]
    async fn wants_context_only_at_the_start_unless_zenzai_is_used() {
        let directory =
            std::env::temp_dir().join(format!("kuzukey-context-test-{}", std::process::id()));
        std::fs::create_dir_all(directory.join("model")).unwrap();
        let settings = directory.join("settings.json");
        let write = |enable: bool| {
            let json = format!(r#"{{"zenzai":{{"enable":{enable}}}}}"#);
            std::fs::write(&settings, json).unwrap();
        };
        let zenzai = cfg!(feature = "zenzai") && shared::cpu_supports_zenzai();

        write(false);
        let service = service(Some(settings.clone()));
        assert!(context_at_start(&service).await);

        for enable in [true, false] {
            service
                .run(|engine| engine.set_context("前の文書", ""))
                .await
                .unwrap();
            write(enable);
            service
                .update_config(Request::new(UpdateConfigRequest::default()))
                .await
                .unwrap();
            assert_eq!(context_at_start(&service).await, !(zenzai && enable));
            let context = service
                .run(|engine| engine.context().to_string())
                .await
                .unwrap();
            assert_eq!(context, if zenzai { "" } else { "前の文書" });
        }

        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[tokio::test]
    async fn saves_the_learning_of_a_dropped_request() {
        let directory =
            std::env::temp_dir().join(format!("kuzukey-save-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let service = service(Some(directory.join("settings.json")));
        let text = service
            .run(|engine| {
                engine.append_text("kyouhaiitenki").suggestions[0]
                    .text
                    .clone()
            })
            .await
            .unwrap();
        let saved = || {
            std::fs::read_dir(directory.join("learning"))
                .is_ok_and(|mut files| files.next().is_some())
        };
        assert!(!saved());

        let engine = Arc::clone(&service.engine);
        let (locked, is_locked) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let holder = std::thread::spawn(move || {
            let _guard = lock(&engine);
            locked.send(()).unwrap();
            released.recv().unwrap();
        });
        is_locked.recv().unwrap();
        let mut request = service.clear_text(Request::new(ClearTextRequest {
            committed_text: text,
            committed_index: 0,
            unknown_text: false,
        }));
        std::future::poll_fn(|context| {
            assert!(request.as_mut().poll(context).is_pending());
            std::task::Poll::Ready(())
        })
        .await;
        drop(request);
        release.send(()).unwrap();
        holder.join().unwrap();

        let deadline = std::time::Instant::now() + SAVE_DELAY + Duration::from_secs(20);
        while !saved() {
            assert!(std::time::Instant::now() < deadline, "not saved");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        // 最初のファイルができても、保存はまだ続いている
        drop(lock(&service.engine));
        drop(service);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[tokio::test]
    async fn runs_requests_in_the_order_they_arrived() {
        let service = service(None);
        let engine = Arc::clone(&service.engine);
        let (locked, is_locked) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let holder = std::thread::spawn(move || {
            let _guard = lock(&engine);
            locked.send(()).unwrap();
            released.recv().unwrap();
        });
        is_locked.recv().unwrap();
        let append = |text: &'static str| {
            Box::pin(service.run(move |engine| engine.append_text(text).hiragana))
        };
        let mut first = append("a");
        let mut second = append("i");
        let mut third = append("u");
        std::future::poll_fn(|context| {
            assert!(first.as_mut().poll(context).is_pending());
            assert!(second.as_mut().poll(context).is_pending());
            assert!(third.as_mut().poll(context).is_pending());
            Poll::Ready(())
        })
        .await;
        drop(second);
        release.send(()).unwrap();
        holder.join().unwrap();

        assert_eq!(first.await.unwrap(), "あ");
        assert_eq!(third.await.unwrap(), "あいう");
    }

    #[tokio::test]
    async fn reconverts_in_the_order_requests_arrived() {
        let service = service(None);
        service.run(|engine| engine.append_text("a")).await.unwrap();
        let mut reconvert = service.reconvert(Request::new(ReconvertRequest {
            text: "\n".to_string(),
        }));
        let mut append = Box::pin(service.run(|engine| engine.append_text("i").hiragana));
        std::future::poll_fn(|context| {
            assert!(reconvert.as_mut().poll(context).is_pending());
            assert!(append.as_mut().poll(context).is_pending());
            Poll::Ready(())
        })
        .await;
        reconvert.await.unwrap();
        assert_eq!(append.await.unwrap(), "い");
    }

    #[tokio::test]
    async fn passes_private_input_to_the_engine() {
        let service = service(None);
        for private_input in [true, false] {
            service
                .set_context(Request::new(SetContextRequest {
                    private_input,
                    ..Default::default()
                }))
                .await
                .unwrap();
            let passed = service.run(|engine| engine.private_input()).await.unwrap();
            assert_eq!(passed, private_input);
        }
    }

    #[tokio::test]
    async fn recovers_from_a_panic_in_the_engine() {
        let service = service(None);
        service
            .run(|engine| engine.append_text("ka"))
            .await
            .unwrap();

        let failed = service.run(|_| panic!("engine panic for test")).await;
        assert_eq!(failed.unwrap_err().code(), tonic::Code::Internal);

        let composing_text = service.run(|engine| engine.append_text("a")).await.unwrap();
        assert_eq!(composing_text.hiragana, "あ");
    }
}
