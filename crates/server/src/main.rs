use azookey_server::engine::{Engine, EnginePaths};
use azookey_server::service::MyAzookeyService;
use azookey_server::settings::default_settings_path;
use azookey_server::TonicNamedPipeServer;
use shared::proto::azookey_service_server::AzookeyServiceServer;
use tonic::transport::Server;
use tonic_reflection::server::Builder as ReflectionBuilder;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("AzookeyServer started");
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

    let service = MyAzookeyService::new(engine);

    println!("AzookeyServer listening");

    Server::builder()
        .add_service(AzookeyServiceServer::new(service))
        .add_service(
            ReflectionBuilder::configure()
                .register_encoded_file_descriptor_set(shared::proto::FILE_DESCRIPTOR_SET)
                .build_v1()?,
        )
        .serve_with_incoming(TonicNamedPipeServer::new("azookey_server"))
        .await?;

    Ok(())
}
