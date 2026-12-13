//! gRPC のサービス。変換は時間がかかるので、`spawn_blocking` の中で行う。

use std::sync::{Arc, Mutex, MutexGuard};

use shared::proto::kuzukey_service_server::KuzukeyService;
use shared::proto::{
    AppendTextRequest, AppendTextResponse, ClearTextRequest, ClearTextResponse, MoveCursorRequest,
    MoveCursorResponse, RemoveTextRequest, RemoveTextResponse, SetContextRequest,
    SetContextResponse, ShrinkTextRequest, ShrinkTextResponse, UpdateConfigRequest,
    UpdateConfigResponse,
};
use tonic::{Request, Response, Status};

use crate::engine::Engine;

pub struct MyKuzukeyService {
    // 編集と候補の計算を同じロックの中で行い、間に別の要求が割り込まないようにする
    engine: Arc<Mutex<Engine>>,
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
            engine: Arc::new(Mutex::new(engine)),
        }
    }

    #[allow(clippy::result_large_err)]
    async fn run<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut Engine) -> T + Send + 'static,
    ) -> Result<T, Status> {
        let engine = Arc::clone(&self.engine);
        tokio::task::spawn_blocking(move || operation(&mut lock(&engine)))
            .await
            .map_err(|error| Status::internal(format!("conversion failed: {error}")))
    }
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
        _: Request<ClearTextRequest>,
    ) -> Result<Response<ClearTextResponse>, Status> {
        self.run(Engine::clear_text).await?;
        Ok(Response::new(ClearTextResponse {}))
    }

    async fn shrink_text(
        &self,
        request: Request<ShrinkTextRequest>,
    ) -> Result<Response<ShrinkTextResponse>, Status> {
        let offset = request.into_inner().offset;
        let composing_text = self.run(move |engine| engine.shrink_text(offset)).await?;

        Ok(Response::new(ShrinkTextResponse {
            composing_text: Some(composing_text),
        }))
    }

    async fn set_context(
        &self,
        request: Request<SetContextRequest>,
    ) -> Result<Response<SetContextResponse>, Status> {
        let context = request.into_inner().context;
        self.run(move |engine| engine.set_context(&context)).await?;
        Ok(Response::new(SetContextResponse {}))
    }

    async fn update_config(
        &self,
        _: Request<UpdateConfigRequest>,
    ) -> Result<Response<UpdateConfigResponse>, Status> {
        self.run(Engine::load_config).await?;
        Ok(Response::new(UpdateConfigResponse {}))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::engine::EnginePaths;

    #[tokio::test]
    async fn recovers_from_a_panic_in_the_engine() {
        let storage = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary");
        let engine = Engine::new(EnginePaths {
            dictionary_directory: storage.join("azooKey_dictionary_storage/Dictionary"),
            emoji_dictionary_file: storage
                .join("azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E15.1.txt"),
            zenzai_weight_file: PathBuf::new(),
            settings_file: None,
        })
        .unwrap();
        let service = MyKuzukeyService::new(engine);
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
