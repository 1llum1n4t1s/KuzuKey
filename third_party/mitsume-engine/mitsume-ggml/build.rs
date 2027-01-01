//! `cpp` を、llama-cpp-sys-2 が持つ ggml のヘッダーに対してコンパイルする（ggml の本体はそちらのものを使う）。

use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ggml = root.join("../../llama-cpp-sys-2/llama.cpp/ggml/include");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=cpp");
    println!("cargo:rerun-if-changed={}", ggml.display());
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .opt_level(2)
        .define("NDEBUG", None)
        .define("_CRT_SECURE_NO_WARNINGS", None)
        .flag_if_supported("/utf-8")
        .flag_if_supported("/EHs")
        .warnings(false)
        .include(root.join("cpp"))
        .include(ggml)
        .file(root.join("cpp/ggml_pruner.cpp"))
        .file(root.join("cpp/ggml_charlm.cpp"))
        .compile("mitsume_ggml_bridge");
}
