use std::{env, path::PathBuf};

fn main() {
    let project_dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    let out_dir = env::var("OUT_DIR").unwrap();

    // protoc を PC に入れなくてもビルドできるよう、同梱の protoc を使う
    // （PROTOC が指定されていればそちらを優先する）。
    if env::var_os("PROTOC").is_none() {
        let protoc = protoc_bin_vendored::protoc_bin_path().unwrap();
        env::set_var("PROTOC", protoc);
    }

    tonic_prost_build::configure()
        .build_server(true)
        .file_descriptor_set_path(PathBuf::from(out_dir).join("kuzukey_service_descriptor.bin"))
        .compile_protos(
            &[
                format!("{}/service.proto", project_dir),
                format!("{}/window.proto", project_dir),
            ],
            std::slice::from_ref(&project_dir),
        )
        .unwrap();
}
