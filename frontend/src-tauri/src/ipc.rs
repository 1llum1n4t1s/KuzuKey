use anyhow::Result;
use shared::pipe::connect;
use shared::proto::kuzukey_service_client::KuzukeyServiceClient;
use std::{sync::Arc, time::Duration};
use tokio::time;
use tonic::transport::Endpoint;
use tower::service_fn;

const SERVER_TIMEOUT: Duration = Duration::from_secs(3);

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

    fn send_update_config(&mut self, reset_learning: bool) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::UpdateConfigRequest { reset_learning });
        // 応答しない server を待ち続けない（コマンドは画面のスレッドで動く）
        self.runtime.clone().block_on(async {
            time::timeout(SERVER_TIMEOUT, self.kuzukey_client.update_config(request)).await
        })??;

        Ok(())
    }
}
