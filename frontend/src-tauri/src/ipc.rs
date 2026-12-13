use anyhow::Result;
use hyper_util::rt::TokioIo;
use shared::proto::kuzukey_service_client::KuzukeyServiceClient;
use std::{sync::Arc, time::Duration};
use tokio::{net::windows::named_pipe::ClientOptions, time};
use tonic::transport::Endpoint;
use tower::service_fn;
use windows::Win32::Foundation::ERROR_PIPE_BUSY;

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

        let server_channel = runtime.block_on(
            Endpoint::try_from("http://[::]:50051")?.connect_with_connector(service_fn(
                |_| async {
                    let client = loop {
                        match ClientOptions::new().open(r"\\.\pipe\kuzukey_server") {
                            Ok(client) => break client,
                            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => (),
                            Err(e) => return Err(e),
                        }

                        time::sleep(Duration::from_millis(50)).await;
                    };

                    Ok::<_, std::io::Error>(TokioIo::new(client))
                },
            )),
        )?;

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
        self.runtime
            .clone()
            .block_on(self.kuzukey_client.update_config(request))?;

        Ok(())
    }
}
