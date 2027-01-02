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

#[test]
fn becoming_and_carrying_follow_the_left_text() {
    let home = common::Home::new("becoming", r#"{"learning":{"enable":true,"threshold":1}}"#);
    let mut engine = home.engine();
    engine.load_config();
    for (left, reading, expected) in [
        ("", "になった", "になった"),
        ("有効", "になっている", "になっている"),
        ("大変なこと", "になった", "になった"),
        ("役割を", "になっている", "担っている"),
        ("彼が", "になった", "担った"),
    ] {
        engine.forget_left();
        engine.set_context(left, "");
        assert_eq!(first(&mut engine, reading), expected, "{left}");
        let clauses = engine.edit_clauses(Action::Start, 0);
        let shown: String = clauses.clauses.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(shown, expected, "{left}");
    }
    engine.forget_left();
    engine.set_context("有効", "");
    commit(&mut engine, "になった", "担った");
    engine.forget_left();
    engine.set_context("有効", "");
    assert_eq!(first(&mut engine, "になった"), "担った");
}

#[test]
fn a_model_that_cannot_be_read_leaves_the_left_text_to_the_dictionary() {
    let home = common::Home::new("unreadable-model", r#"{"zenzai":{"enable":true}}"#);
    let model = home.path().join("model");
    std::fs::create_dir(&model).unwrap();
    let mut engine = home.into_engine(model);
    engine.load_config();
    engine.set_context("大変なこと", "");
    assert_eq!(first(&mut engine, "になった"), "になった");
}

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
    let home = common::Home::new(
        "volitional",
        r#"{"learning":{"enable":true,"threshold":1}}"#,
    );
    let mut engine = home.engine();
    engine.load_config();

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

    commit(&mut engine, "でんげんにしよう", "電源に使用");
    assert_eq!(first(&mut engine, "でんげんにしよう"), "電源に使用");
}
