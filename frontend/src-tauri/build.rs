fn main() {
    // アイコンを差し替えたときに、埋め込み済みのリソースを作り直す
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
