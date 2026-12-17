//! 配布するものと同じ辞書を使うための共通部分。

use std::path::PathBuf;

use kuzukey_server::engine::EnginePaths;

/// `scripts/Build-Dictionary.ps1` が作った辞書。
pub fn dictionary_directory() -> PathBuf {
    let directory =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/dictionary/Dictionary");
    assert!(
        directory.join("scoring.json").is_file(),
        "変換辞書がありません。先に scripts/Build-Dictionary.ps1 を実行してください"
    );
    directory
}

#[allow(dead_code)]
pub fn paths(
    zenzai_weight_file: impl Into<PathBuf>,
    settings_file: Option<PathBuf>,
) -> EnginePaths {
    EnginePaths {
        dictionary_directory: dictionary_directory(),
        emoji_dictionary_file: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
            "../../engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E15.1.txt",
        ),
        zenzai_weight_file: zenzai_weight_file.into(),
        // 利用者のフォルダーには書かず、設定と同じ一時フォルダーに置く
        history_file: settings_file
            .as_deref()
            .map(|file| file.with_file_name("history.json")),
        settings_file,
    }
}
