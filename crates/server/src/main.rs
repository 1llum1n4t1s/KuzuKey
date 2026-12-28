use kuzukey_server::engine::{Engine, EnginePaths};
use kuzukey_server::service::MyKuzukeyService;
use kuzukey_server::settings::{default_history_path, default_settings_path};
use shared::pipe::TonicNamedPipeServer;
use shared::proto::kuzukey_service_server::KuzukeyServiceServer;
use tonic::transport::Server;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 言い換えの推論の子プロセスは、ログも優先度の変更もせずに分かれる
    if std::env::args().nth(1).as_deref() == Some(rewrite::WORKER_ARGUMENT) {
        rewrite::worker::main();
        return Ok(());
    }
    serve()
}

#[tokio::main]
async fn serve() -> Result<(), Box<dyn std::error::Error>> {
    shared::log::start("server");
    let result = run().await;
    if let Err(error) = &result {
        shared::log::write("ERROR", error);
    }
    result
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    // 重ねて起動した server は、同じ学習・辞書のファイルを同時に書くので終える。印は終了まで持つ
    let _instance = match shared::instance::single_instance("Local\\KuzuKeyServer") {
        Ok(None) => {
            shared::log::write("INFO", &"Another kuzukey-server.exe is running; exiting");
            return Ok(());
        }
        Ok(instance) => instance,
        Err(error) => {
            shared::log_error!("Failed to create the server mutex: {error}");
            None
        }
    };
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
    service.start_rewrite();

    println!("KuzuKeyServer listening");

    Server::builder()
        .add_service(KuzukeyServiceServer::new(service))
        .serve_with_incoming(TonicNamedPipeServer::new(shared::pipe::SERVER))
        .await?;

    Ok(())
}
