//! 読み全体の、ほかの区切り方・表記の候補。

use std::path::{Path, PathBuf};

use kuzukey_server::engine::Engine;
use shared::proto::Suggestion;

mod common;

fn engine(settings_file: Option<PathBuf>) -> Engine {
    Engine::new(common::paths("./zenz.gguf", settings_file)).unwrap()
}

fn write_settings(directory: &Path) -> PathBuf {
    std::fs::create_dir_all(directory).unwrap();
    let path = directory.join("settings.json");
    std::fs::write(
        &path,
        r#"{"zenzai":{"enable":false,"profile":"","backend":"cpu"}}"#,
    )
    .unwrap();
    path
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

/// 助詞の無い文の区切り方が、文の一部だけの候補より前に並ぶ。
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
        // 読み全体を確定する候補として返す
        let found = &suggestions[at.unwrap()];
        assert_eq!(found.corresponding_count as usize, keys.len());
    }
}

/// 前の打鍵の計算を使い回しても、打ち直した入力の候補と変わらない。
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

/// 足した候補を確定すると覚えて、次から先頭に出る。
#[test]
fn learns_a_chosen_sentence() {
    let directory =
        std::env::temp_dir().join(format!("kuzukey-alternatives-{}", std::process::id()));
    let mut engine = engine(Some(write_settings(&directory)));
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

    drop(engine);
    std::fs::remove_dir_all(&directory).unwrap();
}
