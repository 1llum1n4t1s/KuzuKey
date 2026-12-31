//! Zenzai が、辞書に 1 語で入っている読みを分けて先頭にしないこと。文の中の語も同じ（ADR-048・067）。
//! モデル（`target/zenz/zenz.gguf`。全体ビルドが取得する）と feature `zenzai-cpu` が要る。
#![cfg(feature = "zenzai-cpu")]

use std::path::PathBuf;

use shared::proto::edit_clauses_request::Action;

mod common;

#[test]
#[ignore = "Zenzai のモデルが要る"]
fn a_dictionary_word_is_not_split_by_zenzai() {
    let model = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/zenz/zenz.gguf");
    assert!(model.is_file(), "モデルがありません: {}", model.display());
    let settings = r#"{"zenzai":{"enable":true,"profile":""}}"#;
    let mut engine = common::Home::new("dictionary-words", settings).into_engine(model);
    engine.load_config();

    for (context, reading, expected) in [
        ("", "みしてい", "未指定"),
        ("Nuntiusへのeffort設定は", "みしてい", "未指定"),
        ("", "みていぎ", "未定義"),
        ("", "ぎいんのふたいほとっけん", "議員の不逮捕特権"),
        ("", "せんごはだかいっかんから", "戦後裸一貫から"),
        ("", "きょうは", "今日は"),
        ("", "かいました", "買いました"),
        ("", "あーかいぶずみもふくむ", "アーカイブ済みも含む"),
        ("", "もじさくじょ", "文字削除"),
        ("左で", "もじさくじょ", "文字削除"),
        ("ケース", "もじさくした", "も自作した"),
        ("有効", "になっている", "になっている"),
        ("重要な役割を", "になっている", "担っている"),
    ] {
        engine.clear_text();
        engine.forget_left();
        engine.set_context(context, "");
        let mut first = String::new();
        for c in reading.chars() {
            let composing = engine.append_text(&c.to_string());
            first = composing
                .suggestions
                .first()
                .map_or_else(String::new, |s| s.text.clone());
        }
        assert_eq!(first, expected, "{reading}");
        let clauses = engine.edit_clauses(Action::Start, 0);
        let shown: String = clauses.clauses.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(shown, expected, "{reading}");
    }

    engine.clear_text();
    engine.forget_left();
    engine.set_context("", "");
    for (index, key) in "mishiteihaokashii".chars().enumerate() {
        let composing = engine.append_text(&key.to_string());
        if index >= "mishitei".len() - 1 {
            let first = composing.suggestions.first().map(|s| s.text.as_str());
            assert!(
                first.is_some_and(|text| text.starts_with("未指定")),
                "{index}: {first:?}"
            );
        }
    }
}
