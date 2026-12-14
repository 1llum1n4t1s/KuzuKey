//! ライブ変換中の最初の Space（文節変換の開始）で、表示している文字列が変わらないことを確かめる。

use std::path::PathBuf;

use kuzukey_server::engine::{Engine, EnginePaths};
use shared::proto::edit_clauses_request::Action;

fn engine(zenz: &str) -> Engine {
    let storage = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary");
    let settings = std::env::temp_dir().join("kuzukey-clause-start-test.json");
    let json = r#"{"zenzai":{"enable":true,"profile":"","backend":"cpu"}}"#;
    std::fs::write(&settings, json).unwrap();
    let mut engine = Engine::new(EnginePaths {
        dictionary_directory: storage.join("azooKey_dictionary_storage/Dictionary"),
        emoji_dictionary_file: storage
            .join("azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E15.1.txt"),
        zenzai_weight_file: PathBuf::from(zenz),
        settings_file: Some(settings),
    })
    .unwrap();
    engine.load_config();
    engine
}

#[test]
fn first_space_keeps_the_shown_text() {
    let Ok(zenz) = std::env::var("KUZUKEY_ZENZ_GGUF") else {
        return;
    };
    let mut engine = engine(&zenz);
    let mut different = Vec::new();
    for romaji in [
        "kyouhaiitenki",
        "kyouhaiitenkidesune",
        "kyouhaiitenkidesu",
        "watasinonamaehanakamuradesu",
        "hashiwohashinowatatteiku",
        "konnitiha",
        "arigatougozaima",
        "ashitamoyorosikuonegaisimasu",
        "tokyotokkyokyokakyoku",
        "niwaniwaniwaniwatorigairu",
        "kaigihasanjikarahajimemasu",
        "sorehachigaitoomoimasu",
        // 確定して学習した後の、同じ読みと続きの読み
        "kyouhaiitenki",
        "kyouhaiitenkidesune",
        "watasinonamaehanakamuradesu",
    ] {
        engine.clear_text();
        // 打っている間と同じく、1 字ずつ入れる
        let mut composing = engine.append_text(&romaji[..1]);
        for index in 1..romaji.len() {
            composing = engine.append_text(&romaji[index..index + 1]);
        }
        let shown = composing
            .suggestions
            .first()
            .map(|s| format!("{}{}", s.text, s.subtext))
            .unwrap_or_default();
        let clauses: String = engine
            .edit_clauses(Action::Start, 1)
            .clauses
            .iter()
            .map(|clause| clause.text.as_str())
            .collect();
        engine.commit_text(&clauses, 0);
        if shown != clauses {
            different.push(format!("{romaji}: {shown} -> {clauses}"));
        }
    }
    assert!(different.is_empty(), "{different:#?}");
}
