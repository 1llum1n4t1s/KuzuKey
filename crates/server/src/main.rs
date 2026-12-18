use kuzukey_server::engine::{Engine, EnginePaths};
use kuzukey_server::service::MyKuzukeyService;
use kuzukey_server::settings::{default_history_path, default_settings_path};
use shared::pipe::TonicNamedPipeServer;
use shared::proto::kuzukey_service_server::KuzukeyServiceServer;
use tonic::transport::Server;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    shared::log::start("server");
    let result = run().await;
    if let Err(error) = &result {
        shared::log::write("ERROR", error);
    }
    result
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    println!("KuzuKeyServer started");
    shared::priority::raise_for_input();
    // 辞書は実行ファイルと同じフォルダーにある
    let current_exe = std::env::current_exe()?;
    let directory = current_exe
        .parent()
        .ok_or("executable has no parent directory")?;
    let mut paths = EnginePaths::in_directory(directory, default_settings_path());
    paths.history_file = default_history_path();
    let engine = match Engine::new(paths) {
        Ok(engine) => engine,
        Err(error) => {
            shared::log_error!("{error}");
            std::process::exit(1);
        }
    };

    let service = MyKuzukeyService::new(engine);
    service.warm_predictions_later();
    service.start_dictionary_sync();

    println!("KuzuKeyServer listening");

    Server::builder()
        .add_service(KuzukeyServiceServer::new(service))
        .serve_with_incoming(TonicNamedPipeServer::new(shared::pipe::SERVER))
        .await?;

    Ok(())
}
