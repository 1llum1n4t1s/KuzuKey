use std::env;

fn main() {
    let project_dir = env::var("CARGO_MANIFEST_DIR").unwrap();

    if env::var_os("PROTOC").is_none() {
        let protoc = protoc_bin_vendored::protoc_bin_path().unwrap();
        env::set_var("PROTOC", protoc);
    }

    tonic_prost_build::configure()
        .build_server(true)
        .compile_protos(
            &[
                format!("{}/service.proto", project_dir),
                format!("{}/window.proto", project_dir),
            ],
            std::slice::from_ref(&project_dir),
        )
        .unwrap();
}
