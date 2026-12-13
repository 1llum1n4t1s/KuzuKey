use anyhow::Result;
use hyper_util::rt::TokioIo;
use shared::proto::kuzukey_service_client::KuzukeyServiceClient;
use std::{os::windows::io::IntoRawHandle, sync::Arc, time::Duration};
use tokio::{net::windows::named_pipe::NamedPipeClient, time};
use tonic::transport::Endpoint;
use tower::service_fn;
use windows::Win32::Foundation::ERROR_PIPE_BUSY;

const SERVER_TIMEOUT: Duration = Duration::from_secs(3);

/// このセッションのパイプに接続する。
async fn connect(base: &'static str) -> std::io::Result<TokioIo<NamedPipeClient>> {
    let pipe = loop {
        match shared::pipe::open(base) {
            Ok(pipe) => break pipe,
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => (),
            Err(e) => return Err(e),
        }

        time::sleep(Duration::from_millis(50)).await;
    };
    // SAFETY: open は overlapped のハンドルを返し、所有権をここで渡す。
    let client = unsafe { NamedPipeClient::from_raw_handle(pipe.into_raw_handle()) }?;

    Ok(TokioIo::new(client))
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

    fn send_update_config(&mut self, reset_learning: bool) -> anyhow::Result<()> {
        let request = tonic::Request::new(shared::proto::UpdateConfigRequest { reset_learning });
        // 応答しない server を待ち続けない（コマンドは画面のスレッドで動く）
        self.runtime.clone().block_on(async {
            time::timeout(SERVER_TIMEOUT, self.kuzukey_client.update_config(request)).await
        })??;

        Ok(())
    }
}
