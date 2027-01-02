use std::path::PathBuf;

use kuzukey_server::engine::Engine;
use shared::proto::Suggestion;

mod common;

fn engine(settings_file: Option<PathBuf>) -> Engine {
    Engine::new(common::paths("./none", settings_file)).unwrap()
}

fn type_keys(engine: &mut Engine, keys: &str) -> Vec<Suggestion> {
    keys.chars()
        .map(|key| engine.append_text(&key.to_string()).suggestions)
        .last()
        .unwrap()
}

fn texts(suggestions: &[Suggestion]) -> Vec<&str> {
    suggestions.iter().map(|s| s.text.as_str()).collect()
}

#[test]
fn lists_sentences_without_particles() {
    let mut engine = engine(None);
    for (keys, expected) in [
        ("toukatuyosugite", "透過強すぎて"),
        ("kasanakunatta", "傘無くなった"),
        ("kasanakusu", "傘無くす"),
        ("nodokawaita", "喉渇いた"),
    ] {
        engine.clear_text();
        let suggestions = type_keys(&mut engine, keys);
        let at = suggestions.iter().position(|s| s.text == expected);
        let partial = suggestions.iter().position(|s| !s.subtext.is_empty());
        assert!(
            at.is_some() && (partial.is_none() || at < partial),
            "{keys}: {:?}",
            texts(&suggestions)
        );
        let found = &suggestions[at.unwrap()];
        assert_eq!(found.corresponding_count as usize, keys.len());
    }
}

#[test]
fn reused_work_does_not_change_the_candidates() {
    let mut reused = engine(None);
    type_keys(&mut reused, "toukatuyosugite");
    reused.clear_text();
    type_keys(&mut reused, "kasanakunattara");
    let after_edit = reused.remove_text().suggestions;

    let mut fresh = engine(None);
    let expected = type_keys(&mut fresh, "kasanakunatta");
    assert_eq!(texts(&after_edit), texts(&expected));
}

#[test]
fn learns_a_chosen_sentence() {
    let home = common::Home::new(
        "alternatives",
        r#"{"zenzai":{"enable":false,"profile":""}}"#,
    );
    let mut engine = engine(Some(home.settings_file()));
    engine.load_config();
    let before = type_keys(&mut engine, "kasanakunatta");
    let index = before
        .iter()
        .position(|s| s.text == "傘無くなった")
        .unwrap();
    assert!(index > 0);
    engine.commit_text("傘無くなった", index as i32);

    let after = type_keys(&mut engine, "kasanakunatta");
    assert_eq!(after[0].text, "傘無くなった", "{:?}", texts(&after));
    assert!(after[0].learned);
}
