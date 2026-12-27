use anyhow::Result;
use shared::pipe::connect;
use shared::proto::kuzukey_service_client::KuzukeyServiceClient;
use std::{sync::Arc, time::Duration};
use tokio::time;
use tonic::transport::Endpoint;
use tower::service_fn;

const SERVER_TIMEOUT: Duration = Duration::from_secs(3);

/// 画面に渡す、言い換えのモデルの状態（`components/rewrite-settings.tsx` の型と同じ）。
#[derive(Debug, serde::Serialize)]
pub struct RewriteStatus {
    state: &'static str,
    received: u64,
    total: u64,
    error: Option<&'static str>,
}

impl RewriteStatus {
    fn without_server(state: &'static str) -> Self {
        Self {
            state,
            received: 0,
            total: 0,
            error: None,
        }
    }
}

impl From<shared::proto::GetRewriteStatusResponse> for RewriteStatus {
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
            },
        }
    }
}

// connect to kkc server
#[derive(Debug, Clone)]
pub struct IPCService {
    // kkc server client
    kuzukey_client: KuzukeyServiceClient<tonic::transport::channel::Channel>,
    runtime: Arc<tokio::runtime::Runtime>,
}

impl IPCService {
    pub fn new() -> Result<Self> {
        let runtime = tokio::runtime::Runtime::new()?;

        // server が動いていなくても設定アプリは起動する。接続は呼び出しのときに行い、
        // 失敗はその呼び出しのエラーになる（次の呼び出しで接続し直す）。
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

// implement methods to interact with kkc server
impl IPCService {
    pub fn update_config(&mut self) -> anyhow::Result<()> {
        self.send_update_config(false)
    }

    /// 設定を読み直させたうえで、学習した入力履歴を消させる。
    pub fn reset_learning(&mut self) -> anyhow::Result<()> {
        self.send_update_config(true)
    }

    /// 言い換えのモデルの状態を尋ねる。`retry` は失敗した取得をやり直させる。
    /// server に届かない場合も、画面に出す状態にして返す。
    pub fn rewrite_status(&mut self, retry: bool) -> RewriteStatus {
        let request = tonic::Request::new(shared::proto::GetRewriteStatusRequest { retry });
        let response = self.runtime.clone().block_on(async {
            time::timeout(
                SERVER_TIMEOUT,
                self.kuzukey_client.get_rewrite_status(request),
            )
            .await
        });
        match response {
            Ok(Ok(response)) => RewriteStatus::from(response.into_inner()),
            // この呼び出しを知らない、更新前の server
            Ok(Err(status)) if status.code() == tonic::Code::Unimplemented => {
                RewriteStatus::without_server("outdated")
            }
            Ok(Err(_)) | Err(_) => RewriteStatus::without_server("unreachable"),
        }
    }

    fn send_update_config(&mut self, reset_learning: bool) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::UpdateConfigRequest { reset_learning });
        // 応答しない server を待ち続けない（保存の順番待ちが後ろで詰まる）
        self.runtime.clone().block_on(async {
            time::timeout(SERVER_TIMEOUT, self.kuzukey_client.update_config(request)).await
        })??;

        Ok(())
    }
}
