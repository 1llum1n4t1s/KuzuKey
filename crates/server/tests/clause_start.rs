//! ライブ変換中の最初の Space（文節変換の開始）で、表示している文字列が変わらないことを確かめる。
//! モデル（`target/model`。`cargo make fetch_model`）と feature `zenzai-cpu` が要る。環境変数 `KUZUKEY_MODEL` にモデルを指定して
//! `cargo test -p kuzukey-server --features zenzai-cpu --test clause_start -- --ignored`。
#![cfg(feature = "zenzai-cpu")]

use shared::proto::edit_clauses_request::Action;

mod common;

fn engine(model: &str) -> common::TempEngine {
    let json = r#"{"zenzai":{"enable":true,"profile":"","backend":"cpu"}}"#;
    let mut engine = common::Home::new("clause-start-test", json).into_engine(model);
    engine.load_config();
    engine
}

#[test]
#[ignore = "ニューラル変換のモデルが要る"]
fn first_space_keeps_the_shown_text() {
    let model = std::env::var("KUZUKEY_MODEL").expect("KUZUKEY_MODEL");
    let mut engine = engine(&model);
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
        "kyouhaiitenki",
        "kyouhaiitenkidesune",
        "watasinonamaehanakamuradesu",
    ] {
        engine.clear_text();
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
