//! ライブ変換中の最初の Space（文節変換の開始）で、表示している文字列が変わらないことを確かめる。
//! モデル（`target/zenz/zenz.gguf`）と feature `zenzai-cpu` が要る。環境変数 `KUZUKEY_ZENZ_GGUF` にモデルを指定して
//! `cargo test -p kuzukey-server --features zenzai-cpu --test clause_start -- --ignored`。
#![cfg(feature = "zenzai-cpu")]

use shared::proto::edit_clauses_request::Action;

mod common;

fn engine(zenz: &str) -> common::TempEngine {
    let json = r#"{"zenzai":{"enable":true,"profile":"","backend":"cpu"}}"#;
    let mut engine = common::Home::new("clause-start-test", json).into_engine(zenz);
    engine.load_config();
    engine
}

#[test]
#[ignore = "Zenzai のモデルが要る"]
fn first_space_keeps_the_shown_text() {
    let zenz = std::env::var("KUZUKEY_ZENZ_GGUF").expect("KUZUKEY_ZENZ_GGUF");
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
