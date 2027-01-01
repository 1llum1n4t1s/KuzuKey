use anyhow::Result;
use shared::pipe::connect;
use shared::proto::kuzukey_service_client::KuzukeyServiceClient;
use std::{sync::Arc, time::Duration};
use tokio::time;
use tonic::transport::Endpoint;
use tower::service_fn;

const SERVER_TIMEOUT: Duration = Duration::from_secs(3);

/// 画面に渡す、モデルの状態（`components/model-status.tsx` の型と同じ）。
#[derive(Debug, serde::Serialize)]
pub struct ModelStatus {
    state: &'static str,
    received: u64,
    total: u64,
    error: Option<&'static str>,
}

impl ModelStatus {
    fn without_server(state: &'static str) -> Self {
        Self {
            state,
            received: 0,
            total: 0,
            error: None,
        }
    }
}

impl From<shared::proto::GetRewriteStatusResponse> for ModelStatus {
    fn from(response: shared::proto::GetRewriteStatusResponse) -> Self {
        use shared::proto::get_rewrite_status_response::{Error, State};

        Self {
            state: match response.state() {
                State::Off => "off",
                State::Unsupported => "unsupported",
                State::Downloading => "downloading",
                State::Verifying => "verifying",
                State::Ready => "ready",
                State::Failed => "failed",
            },
            received: response.received,
            total: response.total,
            error: match response.error() {
                Error::None => None,
                Error::Network => Some("network"),
                Error::DiskFull => Some("disk_full"),
                Error::Corrupt => Some("corrupt"),
                Error::Storage => Some("storage"),
                Error::Load => Some("load"),
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct IPCService {
    kuzukey_client: KuzukeyServiceClient<tonic::transport::channel::Channel>,
    runtime: Arc<tokio::runtime::Runtime>,
}

impl IPCService {
    pub fn new() -> Result<Self> {
        let runtime = tokio::runtime::Runtime::new()?;

        let server_channel = {
            let _guard = runtime.enter();
            Endpoint::try_from("http://[::]:50051")?
                .connect_with_connector_lazy(service_fn(|_| connect(shared::pipe::SERVER)))
        };

        let kuzukey_client = KuzukeyServiceClient::new(server_channel);

        Ok(Self {
            kuzukey_client,
            runtime: Arc::new(runtime),
        })
    }
}

impl IPCService {
    pub fn update_config(&mut self) -> anyhow::Result<()> {
        self.send_update_config(false)
    }

    /// 設定を読み直させたうえで、学習した入力履歴を消させる。
    pub fn reset_learning(&mut self) -> anyhow::Result<()> {
        self.send_update_config(true)
    }

    /// 言い換えのモデルの状態を尋ねる。`retry` は失敗した取得をやり直させる。
    pub fn rewrite_status(&mut self, retry: bool) -> ModelStatus {
        let mut client = self.kuzukey_client.clone();
        self.model_status(async move {
            client
                .get_rewrite_status(shared::proto::GetRewriteStatusRequest { retry })
                .await
        })
    }

    /// ニューラル変換のモデルの状態を尋ねる。`retry` は失敗した取得をやり直させる。
    pub fn neural_model_status(&mut self, retry: bool) -> ModelStatus {
        let mut client = self.kuzukey_client.clone();
        self.model_status(async move {
            client
                .get_neural_model_status(shared::proto::GetRewriteStatusRequest { retry })
                .await
        })
    }

    /// server に届かない場合も、画面に出す状態にして返す。
    fn model_status(
        &self,
        request: impl std::future::Future<
            Output = Result<
                tonic::Response<shared::proto::GetRewriteStatusResponse>,
                tonic::Status,
            >,
        >,
    ) -> ModelStatus {
        let response = self
            .runtime
            .block_on(async { time::timeout(SERVER_TIMEOUT, request).await });
        match response {
            Ok(Ok(response)) => ModelStatus::from(response.into_inner()),
            Ok(Err(status)) if status.code() == tonic::Code::Unimplemented => {
                ModelStatus::without_server("outdated")
            }
            Ok(Err(_)) | Err(_) => ModelStatus::without_server("unreachable"),
        }
    }

    fn send_update_config(&mut self, reset_learning: bool) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::UpdateConfigRequest { reset_learning });
        self.runtime.clone().block_on(async {
            time::timeout(SERVER_TIMEOUT, self.kuzukey_client.update_config(request)).await
        })??;

        Ok(())
    }
}
