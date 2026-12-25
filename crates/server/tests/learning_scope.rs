//! 覚えた 1 語が、同じ読みを含むだけの別の文を変えないこと（engine/rust の ADR-053）。同梱する辞書を使う。

use kuzukey_server::engine::Engine;
use shared::proto::edit_clauses_request::Action;

mod common;

use common::Home;

const SETTINGS: &str =
    r#"{"learning":{"enable":true,"threshold":1},"candidates":{"prediction":false}}"#;

/// (覚える読み, 覚える表記, その読みで始まるか含む別の文)
const CASES: [(&str, &str, &[&str]); 5] = [
    ("み", "身", &["せつびのみ"]),
    ("ないよう", "内容", &["でないようにしてください"]),
    ("だして", "出し手", &["だしてたものは"]),
    ("かく", "書く", &["かくpc"]),
    (
        "むりし",
        "無利子",
        &["むりしなくてもいい", "むりしないでね"],
    ),
];

/// 読み全体を使う候補の (位置, 文字列)。`typed` なら 1 字ずつ打つ。
fn candidates(engine: &mut Engine, reading: &str, typed: bool) -> Vec<(i32, String)> {
    engine.clear_text();
    engine.forget_left();
    engine.set_context("", "");
    let keys: Vec<String> = if typed {
        reading.chars().map(String::from).collect()
    } else {
        vec![reading.to_string()]
    };
    let mut suggestions = Vec::new();
    for key in keys {
        suggestions = engine.append_text(&key).suggestions;
    }
    suggestions
        .into_iter()
        .enumerate()
        .filter(|(_, s)| s.subtext.is_empty())
        .map(|(index, s)| (i32::try_from(index).unwrap(), s.text))
        .collect()
}

fn top(engine: &mut Engine, reading: &str, typed: bool) -> String {
    candidates(engine, reading, typed).remove(0).1
}

#[test]
fn a_learned_word_does_not_change_other_sentences() {
    let home = Home::new("learning-scope", SETTINGS);
    let mut engine = home.engine();
    let mut failures = Vec::new();
    for (reading, word, sentences) in CASES {
        engine.reset_learning().unwrap();
        let before: Vec<[String; 2]> = sentences
            .iter()
            .map(|s| [false, true].map(|typed| top(&mut engine, s, typed)))
            .collect();
        let (index, _) = candidates(&mut engine, reading, false)
            .into_iter()
            .find(|(_, text)| text == word)
            .unwrap_or_else(|| panic!("{reading} の候補に {word} が無い"));
        engine.commit_text(word, index);
        for saved in [false, true] {
            if saved {
                engine.save_learning();
            }
            for typed in [false, true] {
                let chosen = top(&mut engine, reading, typed);
                if chosen != word {
                    failures.push(format!("{reading} saved={saved} typed={typed}: {chosen}"));
                }
                for (sentence, before) in sentences.iter().zip(&before) {
                    let after = top(&mut engine, sentence, typed);
                    let before = &before[usize::from(typed)];
                    if after != *before {
                        failures.push(format!(
                            "{word} {sentence} saved={saved} typed={typed}: {before} → {after}"
                        ));
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// 何度も確定して保存した表記があっても、選び直した直後はその表記が先頭に出る。
#[test]
fn a_word_just_chosen_beats_a_saved_one() {
    let home = Home::new(
        "learning-just-chosen",
        r#"{"learning":{"enable":true,"threshold":1}}"#,
    );
    let mut engine = home.engine();
    for (reading, old, new) in [("はし", "橋", "箸"), ("きかい", "機械", "機会")] {
        engine.reset_learning().unwrap();
        for word in [old, old, old, new] {
            if word == new {
                engine.save_learning();
            }
            let (index, _) = candidates(&mut engine, reading, false)
                .into_iter()
                .find(|(_, text)| text == word)
                .unwrap_or_else(|| panic!("{reading} の候補に {word} が無い"));
            engine.commit_text(word, index);
        }
        for typed in [false, true] {
            assert_eq!(top(&mut engine, reading, typed), new, "typed={typed}");
        }
    }
}

/// 文の `at` 番目の文節を `word` に選び直して確定する。
fn choose_clause(engine: &mut Engine, sentence: &str, at: usize, word: &str) -> String {
    candidates(engine, sentence, false);
    let mut response = engine.edit_clauses(Action::Start, 0);
    for _ in 0..at {
        response = engine.edit_clauses(Action::Focus, 1);
    }
    let index = response
        .candidates
        .iter()
        .position(|candidate| candidate == word)
        .unwrap_or_else(|| panic!("{sentence} の候補に {word} が無い"));
    let response = engine.edit_clauses(Action::Select, i32::try_from(index).unwrap());
    let text: String = response.clauses.iter().map(|c| c.text.as_str()).collect();
    engine.commit_text(&text, 0);
    text
}

/// 文の中で 1 つの文節だけ選び直した表記は、同じ文で次から先頭に出る。文脈に合う同音語は変えない。
#[test]
fn a_clause_chosen_in_a_sentence_comes_back() {
    let home = Home::new("learning-respell", SETTINGS);
    let mut engine = home.engine();
    for (sentence, at, word) in [
        ("えきでおりる", 1, "下りる"),
        ("あめがふりそうなのでかさをもっていく", 3, "もっていく"),
        ("はしでごはんをたべる", 0, "箸で"),
    ] {
        engine.reset_learning().unwrap();
        let text = choose_clause(&mut engine, sentence, at, word);
        for typed in [false, true] {
            assert_eq!(top(&mut engine, sentence, typed), text, "typed={typed}");
        }
        engine.save_learning();
        assert_eq!(top(&mut engine, sentence, true), text, "saved");
    }
    // 最後に覚えた「箸で」は、「橋」が合う文を変えない
    assert_eq!(
        top(&mut engine, "かわにはしをかける", true),
        "川に橋をかける"
    );
}

/// 辞書で読めない語は上限で点が閾値を下回っても、覚えた表記が先頭に戻る。打ち間違い補正が有効でも直さない。
#[test]
fn a_learned_word_the_dictionary_cannot_read_comes_back() {
    let home = Home::new(
        "learning-unreadable",
        r#"{"learning":{"enable":true,"threshold":1},"candidates":{"prediction":false},"input":{"typo_correction":true}}"#,
    );
    let mut engine = home.engine();
    let mut failures = Vec::new();
    for (reading, word, romaji) in [
        ("べんきゅお", "ベンキュオ", Some("bennkyuo")),
        ("れむにほると", "レムニホルト", None),
        ("わかりやすち", "ワカリヤスチ", Some("wakariyasuti")),
    ] {
        engine.reset_learning().unwrap();
        let (index, _) = candidates(&mut engine, reading, false)
            .into_iter()
            .find(|(_, text)| text == word)
            .unwrap_or_else(|| panic!("{reading} の候補に {word} が無い"));
        engine.commit_text(word, index);
        for saved in [false, true] {
            if saved {
                engine.save_learning();
            }
            for typed in [false, true] {
                let chosen = top(&mut engine, reading, typed);
                if chosen != word {
                    failures.push(format!("{reading} saved={saved} typed={typed}: {chosen}"));
                }
            }
            if let Some(romaji) = romaji {
                let chosen = top(&mut engine, romaji, true);
                if chosen != word {
                    failures.push(format!("{romaji} saved={saved}: {chosen}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// 覚えた語の前半を確定して後半を打つと、辞書で読めない後半も先頭に出る。
#[test]
fn the_rest_of_a_learned_word_follows_its_committed_head() {
    let home = Home::new("learning-rest", SETTINGS);
    let mut engine = home.engine();
    let mut failures = Vec::new();
    for (reading, word, head, committed, rest, expected) in [
        (
            "べんきゅお",
            "ベンキュオ",
            "べん",
            "ベン",
            "きゅお",
            "キュオ",
        ),
        (
            "わかりやすち",
            "ワカリヤスチ",
            "わかり",
            "ワカリ",
            "やすち",
            "ヤスチ",
        ),
    ] {
        engine.reset_learning().unwrap();
        let (index, _) = candidates(&mut engine, reading, false)
            .into_iter()
            .find(|(_, text)| text == word)
            .unwrap_or_else(|| panic!("{reading} の候補に {word} が無い"));
        engine.commit_text(word, index);
        for saved in [false, true] {
            if saved {
                engine.save_learning();
            }
            for typed in [false, true] {
                let (index, _) = candidates(&mut engine, head, false)
                    .into_iter()
                    .find(|(_, text)| text == committed)
                    .unwrap_or_else(|| panic!("{head} の候補に {committed} が無い"));
                engine.commit_text(committed, index);
                engine.clear_text();
                let keys: Vec<String> = if typed {
                    rest.chars().map(String::from).collect()
                } else {
                    vec![rest.to_string()]
                };
                let mut chosen = String::new();
                for key in keys {
                    let suggestions = engine.append_text(&key).suggestions;
                    chosen = suggestions
                        .first()
                        .map(|s| format!("{}{}", s.text, s.subtext))
                        .unwrap_or_default();
                }
                if chosen != expected {
                    failures.push(format!(
                        "{head}+{rest} saved={saved} typed={typed}: {chosen}"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// 覚えた語を打つ途中で採った打ち間違いの補正は、語を打ち終えたら当てない。
#[test]
fn a_typo_correction_does_not_replace_a_learned_word() {
    let home = Home::new("learning-typo", SETTINGS);
    let mut engine = home.engine();
    let typed = |engine: &mut Engine, keys: &str| {
        engine.clear_text();
        engine.forget_left();
        engine.set_context("", "");
        let mut suggestions = Vec::new();
        for key in keys.chars() {
            suggestions = engine.append_text(&key.to_string()).suggestions;
        }
        suggestions
    };
    let index = typed(&mut engine, "benkyuo")
        .iter()
        .position(|s| s.text == "べんきゅお")
        .expect("打ったとおりの候補がある");
    engine.commit_text("べんきゅお", i32::try_from(index).unwrap());
    assert_eq!(
        typed(&mut engine, "watasinobenkyuo")[0].text,
        "私のべんきゅお"
    );
}
