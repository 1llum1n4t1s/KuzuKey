// 版の正本は設定アプリの tauri.conf.json。自動アップデートが今の版と比べるために埋め込む。
use std::path::Path;

fn main() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../frontend/src-tauri/tauri.conf.json");
    println!("cargo:rerun-if-changed={}", path.display());

    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{} を読めません: {error}", path.display()));
    let config: serde_json::Value = serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("{} が JSON ではありません: {error}", path.display()));
    let version = config["version"]
        .as_str()
        .unwrap_or_else(|| panic!("{} に version がありません", path.display()));

    let parts: Vec<&str> = version.split('.').collect();
    let numeric = |part: &&str| {
        !part.is_empty()
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && (part.len() == 1 || !part.starts_with('0'))
            && part.parse::<u64>().is_ok()
    };
    assert!(
        parts.len() == 3 && parts.iter().all(numeric),
        "tauri.conf.json の version は x.y.z にしてください: {version}"
    );
    println!("cargo:rustc-env=KUZUKEY_VERSION={version}");
}
