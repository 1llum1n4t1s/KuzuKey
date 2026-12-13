use kuzukey_server::engine::{Engine, EnginePaths};
use kuzukey_server::service::MyKuzukeyService;
use kuzukey_server::settings::default_settings_path;
use kuzukey_server::TonicNamedPipeServer;
use shared::proto::kuzukey_service_server::KuzukeyServiceServer;
use tonic::transport::Server;
use tonic_reflection::server::Builder as ReflectionBuilder;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("KuzuKeyServer started");
    // 辞書は実行ファイルと同じフォルダーにある
    let current_exe = std::env::current_exe()?;
    let directory = current_exe
        .parent()
        .ok_or("executable has no parent directory")?;
    let paths = EnginePaths::in_directory(directory, default_settings_path());
    let engine = match Engine::new(paths) {
        Ok(engine) => engine,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };

    let service = MyKuzukeyService::new(engine);

    println!("KuzuKeyServer listening");

    Server::builder()
        .add_service(KuzukeyServiceServer::new(service))
        .add_service(
            ReflectionBuilder::configure()
                .register_encoded_file_descriptor_set(shared::proto::FILE_DESCRIPTOR_SET)
                .build_v1()?,
        )
        .serve_with_incoming(TonicNamedPipeServer::new(shared::pipe::SERVER))
        .await?;

    Ok(())
}
