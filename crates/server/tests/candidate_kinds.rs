//! 変換候補に含める文字の種類と文字セット（設定の `candidates`）。

use std::path::PathBuf;

use kuzukey_server::engine::Engine;
use shared::proto::edit_clauses_request::Action;

mod common;

struct Fixture {
    engine: Engine,
    directory: PathBuf,
}

impl Fixture {
    /// `candidates` は、設定ファイルの `candidates` の JSON。
    fn new(name: &str, candidates: &str) -> Self {
        let directory =
            std::env::temp_dir().join(format!("kuzukey-kinds-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let settings_file = directory.join("settings.json");
        std::fs::write(
            &settings_file,
            format!(r#"{{"learning":{{"enable":false}},"candidates":{candidates}}}"#),
        )
        .unwrap();
        let engine = Engine::new(common::paths("./zenz.gguf", Some(settings_file))).unwrap();
        Self { engine, directory }
    }

    fn type_keys(&mut self, keys: &str) -> Vec<String> {
        self.engine.clear_text();
        let mut texts = Vec::new();
        for key in keys.chars() {
            let response = self.engine.append_text(&key.to_string());
            texts = response.suggestions.into_iter().map(|s| s.text).collect();
        }
        texts
    }

    /// 入力全体を 1 文節として変換したときの候補。
    fn clause(&mut self, keys: &str) -> Vec<String> {
        self.type_keys(keys);
        self.engine.edit_clauses(Action::Start, 0).candidates
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

/// `expected` は、ひらがな・全角カタカナ・半角カタカナ・ローマ字の有無。
fn assert_kinds(texts: &[String], expected: [bool; 4]) {
    let found = ["かさ", "カサ", "ｶｻ", "kasa"].map(|kind| texts.iter().any(|text| text == kind));
    assert_eq!(found, expected, "{texts:?}");
}

#[test]
fn shows_only_the_chosen_kinds() {
    for (name, candidates, expected) in [
        ("default", "{}", [true, true, true, false]),
        (
            "swapped",
            r#"{"hiragana":false,"katakana":false,"half_katakana":false,"romaji":true}"#,
            [false, false, false, true],
        ),
    ] {
        let mut fixture = Fixture::new(name, candidates);
        let texts = fixture.type_keys("kasa");
        assert_eq!(texts[0], "傘");
        assert_kinds(&texts, expected);
        assert_kinds(&fixture.clause("kasa"), expected);
    }
}

#[test]
fn keeps_the_leading_candidate_and_readings_without_kana() {
    let mut fixture = Fixture::new(
        "leading",
        r#"{"hiragana":false,"katakana":false,"half_katakana":false}"#,
    );
    assert_eq!(fixture.type_keys("arigatou")[0], "ありがとう");
    assert_eq!(fixture.type_keys("terebi")[0], "テレビ");
    assert!(fixture.type_keys("12").contains(&"12".to_string()));
}

/// ローマ字の候補は、文節ごとの打った文字になり、選べる。
#[test]
fn romaji_choice_follows_the_clause() {
    let mut fixture = Fixture::new("romaji", r#"{"romaji":true}"#);
    fixture.type_keys("kyouhatenkidesu");
    fixture.engine.edit_clauses(Action::Start, 0);
    let second = fixture.engine.edit_clauses(Action::Focus, 1);
    let at = second
        .candidates
        .iter()
        .position(|text| text == "tenkidesu");
    let at = at.unwrap_or_else(|| panic!("{:?}", second.candidates));
    let chosen = fixture.engine.edit_clauses(Action::Select, at as i32);
    assert_eq!(chosen.clauses[1].text, "tenkidesu");
    assert_eq!(chosen.candidates, second.candidates);
}

#[test]
fn drops_candidates_outside_the_charset() {
    for (charset, tsukamu, standard) in [
        ("no-surrogate", true, true),
        ("jis-x-0208", true, false),
        ("print-standard", false, true),
    ] {
        let mut fixture = Fixture::new(charset, &format!(r#"{{"charset":"{charset}"}}"#));
        for texts in [fixture.type_keys("tukamu"), fixture.clause("tukamu")] {
            assert_eq!(texts.iter().any(|t| t == "掴む"), tsukamu, "{texts:?}");
            assert_eq!(texts.iter().any(|t| t == "摑む"), standard, "{texts:?}");
        }
        // 絵文字はサロゲート ペア
        let smile = fixture.type_keys("egao");
        assert!(smile.iter().all(|t| !t.contains('😊')), "{smile:?}");
        // 先頭の候補が消えても、文の一部だけの候補を先頭にしない
        let sentence = fixture.type_keys("hoohotukamu");
        assert!(sentence[0].ends_with('む'), "{charset}: {sentence:?}");
    }
}
