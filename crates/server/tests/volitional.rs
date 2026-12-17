//! 「〜にしよう」が「〜に使用」にならないこと。

use kuzukey_server::engine::Engine;
use shared::proto::edit_clauses_request::Action;

mod common;

fn first(engine: &mut Engine, reading: &str) -> String {
    engine.clear_text();
    let composing = engine.append_text(reading);
    composing
        .suggestions
        .first()
        .map(|s| s.text.clone())
        .unwrap_or_default()
}

#[test]
fn a_particle_and_shiyou_ends_as_kana() {
    let mut engine = Engine::new(common::paths("", None)).unwrap();

    assert_eq!(
        first(&mut engine, "ぺいんこうせいにしよう"),
        "ペイン構成にしよう"
    );
    // ライブ変換を使わないときの Space でも同じ
    let clauses = engine.edit_clauses(Action::Start, 0);
    let shown: String = clauses.clauses.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(shown, "ペイン構成にしよう");

    assert_eq!(first(&mut engine, "よていとしよう"), "予定としよう");
    assert_eq!(first(&mut engine, "でんげんにしようする"), "電源に使用する");

    engine.forget_left();
    assert_eq!(first(&mut engine, "しよう"), "使用");
    engine.set_context("２ペイン構成に", "");
    assert_eq!(first(&mut engine, "しよう"), "しよう");
    engine.set_context("電力を", "");
    assert_eq!(first(&mut engine, "しよう"), "使用");
}

/// 読みを打って、`text` の候補を確定する。
fn commit(engine: &mut Engine, reading: &str, text: &str) {
    engine.clear_text();
    let composing = engine.append_text(reading);
    let index = composing
        .suggestions
        .iter()
        .position(|s| s.text == text)
        .unwrap();
    engine.commit_text(text, i32::try_from(index).unwrap());
    engine.clear_text();
}

#[test]
fn learning_keeps_the_chosen_noun_only_for_the_same_phrase() {
    let directory = std::env::temp_dir().join(format!("kuzukey-volitional-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let settings = directory.join("settings.json");
    std::fs::write(&settings, r#"{"learning":{"enable":true,"threshold":1}}"#).unwrap();
    let mut engine = Engine::new(common::paths("", Some(settings))).unwrap();
    engine.load_config();

    // 別の文で「使用」を覚えていても、「に」の後の「しよう」はかなのまま
    commit(&mut engine, "でんりょくをしようする", "電力を使用する");
    commit(&mut engine, "しよう", "使用");
    commit(&mut engine, "ぺいんこうせいに", "ペイン構成に");
    engine.set_context("ペイン構成に", "");
    assert_eq!(first(&mut engine, "しよう"), "しよう");
    engine.set_context("", "");
    assert_eq!(
        first(&mut engine, "ぺいんこうせいにしよう"),
        "ペイン構成にしよう"
    );

    // 「に使用」を選んで覚えた文は、そのまま
    commit(&mut engine, "でんげんにしよう", "電源に使用");
    assert_eq!(first(&mut engine, "でんげんにしよう"), "電源に使用");
    drop(engine);
    std::fs::remove_dir_all(directory).unwrap();
}
