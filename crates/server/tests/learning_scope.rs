//! 覚えた 1 語が、同じ読みを含むだけの別の文を変えないこと（engine/rust の ADR-053）。同梱する辞書を使う。

use kuzukey_server::engine::Engine;
use shared::proto::edit_clauses_request::Action;

mod common;

use common::Home;

const SETTINGS: &str =
    r#"{"learning":{"enable":true,"threshold":1},"candidates":{"prediction":false}}"#;

/// (覚える読み, 覚える表記, その読みで始まるか含む別の文)
const CASES: [(&str, &str, &[&str]); 6] = [
    ("み", "身", &["せつびのみ"]),
    ("ないよう", "内容", &["でないようにしてください"]),
    (
        "ないように",
        "内容に",
        &["ふえないようにしてください", "おちないようにして"],
    ),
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

/// `reading` の候補から `word` を選んで確定する。
fn choose(engine: &mut Engine, reading: &str, word: &str) {
    let (index, _) = candidates(engine, reading, false)
        .into_iter()
        .find(|(_, text)| text == word)
        .unwrap_or_else(|| panic!("{reading} の候補に {word} が無い"));
    engine.commit_text(word, index);
}

/// 保存した学習に、`word` を語として覚えているか。
fn stored(engine: &mut Engine, home: &Home, word: &str) -> bool {
    engine.save_learning();
    std::fs::read_dir(home.path().join("learning"))
        .unwrap()
        .any(|entry| {
            let entry = entry.unwrap();
            entry.file_name().to_string_lossy().ends_with(".loudstxt3")
                && std::fs::read(entry.path())
                    .unwrap()
                    .windows(word.len())
                    .any(|window| window == word.as_bytes())
        })
}

/// 誤変換のまま何度確定した句も、一度直せば先頭に戻らない。
#[test]
fn a_corrected_phrase_does_not_come_back() {
    let home = Home::new("learning-rejected", SETTINGS);
    let mut engine = home.engine();
    let (reading, wrong, right) = (
        "でないようにしてください",
        "で内容にしてください",
        "出ないようにしてください",
    );
    for way in ["list", "clause", "typing on"] {
        engine.reset_learning().unwrap();
        for _ in 0..4 {
            choose(&mut engine, reading, wrong);
        }
        engine.save_learning();
        assert_eq!(top(&mut engine, reading, true), wrong);
        if way == "clause" {
            candidates(&mut engine, reading, true);
            let response = engine.edit_clauses(Action::Start, 1);
            let text: String = response.clauses.iter().map(|c| c.text.as_str()).collect();
            assert_eq!(text, wrong);
            let response = engine.set_clause_text("出ないように");
            let text: String = response.clauses.iter().map(|c| c.text.as_str()).collect();
            engine.commit_text(&text, 0);
        } else if way == "typing on" {
            // 候補を選んだまま次の文字を打つと、client は全体の確定を ShrinkText で送る
            candidates(&mut engine, reading, false);
            let suggestions = engine.append_text("").suggestions;
            let index = suggestions.iter().position(|s| s.text == right).unwrap();
            let offset = suggestions[index].corresponding_count;
            engine.shrink_text(offset, right, i32::try_from(index).unwrap());
            engine.append_text("あ");
        } else {
            choose(&mut engine, reading, right);
        }
        assert!(!stored(&mut engine, &home, wrong), "{way}");
        for typed in [false, true] {
            assert_ne!(
                top(&mut engine, reading, typed),
                wrong,
                "{way} typed={typed}"
            );
        }
        if way != "clause" {
            assert_eq!(top(&mut engine, reading, true), right);
        }
    }
}

/// 別の候補を選んでも、名前や 1 語の同音語、そのまま確定した句は忘れない。覚えない入力では何も忘れない。
#[test]
fn only_a_rejected_phrase_is_forgotten() {
    let home = Home::new("learning-kept", SETTINGS);
    let mut engine = home.engine();
    let learned = |engine: &mut Engine, reading: &str, word: &str| {
        engine.clear_text();
        engine.forget_left();
        engine
            .append_text(reading)
            .suggestions
            .iter()
            .any(|s| s.text == word && s.learned)
    };
    for (reading, first, second) in [("はし", "橋", "箸"), ("ゆきな", "幸奈", "雪菜")] {
        engine.reset_learning().unwrap();
        choose(&mut engine, reading, first);
        engine.save_learning();
        assert_eq!(top(&mut engine, reading, false), first);
        choose(&mut engine, reading, second);
        assert!(learned(&mut engine, reading, first), "{first}");
    }

    // 漢字の部分だけが違う句は、使い分けているので残す
    for (reading, first, second) in [
        ("いとうさん", "伊藤さん", "伊東さん"),
        ("ささきさん", "佐々木さん", "笹木さん"),
        ("うつした", "写した", "移した"),
    ] {
        engine.reset_learning().unwrap();
        choose(&mut engine, reading, first);
        choose(&mut engine, reading, second);
        assert!(stored(&mut engine, &home, first), "{first}");
    }

    let (reading, phrase) = ("でないようにしてください", "で内容にしてください");
    engine.reset_learning().unwrap();
    choose(&mut engine, reading, phrase);
    choose(&mut engine, reading, phrase);
    assert!(learned(&mut engine, reading, phrase));
    engine.set_client(true, true);
    let (index, other) = candidates(&mut engine, reading, false)
        .into_iter()
        .find(|(_, text)| text != phrase)
        .unwrap();
    engine.commit_text(&other, index);
    engine.set_client(true, false);
    assert!(learned(&mut engine, reading, phrase));
}

/// 続きまで読む予測を選んでも、先頭の変換を退けたとはみなさない。
#[test]
fn choosing_a_longer_prediction_forgets_nothing() {
    let home = Home::new(
        "learning-longer",
        r#"{"learning":{"enable":true,"threshold":1}}"#,
    );
    let mut engine = home.engine();
    engine.set_client(true, false);
    let (reading, phrase) = ("でないように", "で内容に");
    let (long_reading, long) = ("でないようにする", "出ないようにする");
    choose(&mut engine, long_reading, long);
    choose(&mut engine, reading, phrase);
    assert_eq!(top(&mut engine, reading, false), phrase);
    engine.set_client(true, false);
    engine.clear_text();
    let suggestions = engine.append_text(reading).suggestions;
    let index = suggestions
        .iter()
        .position(|s| s.text == long && s.reading == long_reading)
        .expect("続きまで読む予測がある");
    engine.commit_text(long, i32::try_from(index).unwrap());
    assert!(stored(&mut engine, &home, phrase));
}

/// ユーザー辞書に登録した語の学習は、別の候補を選んでも忘れない。
#[test]
fn a_registered_word_keeps_its_learning() {
    let home = Home::new("learning-registered", SETTINGS);
    let (reading, word) = ("でないように", "で内容に");
    std::fs::write(
        home.path().join("user_dictionary.json"),
        format!(r#"{{"entries":[{{"reading":"{reading}","word":"{word}","pos":"noun"}}]}}"#),
    )
    .unwrap();
    let mut engine = home.engine();
    engine.load_config();
    choose(&mut engine, reading, word);
    assert_eq!(top(&mut engine, reading, false), word);
    choose(&mut engine, reading, "出ないように");
    assert!(stored(&mut engine, &home, word));
}

/// 助詞の「に」が「2」のまま確定されても、どの確定のしかたでも覚えず、ほかの文の「に」を変えない。
#[test]
fn a_particle_committed_as_a_number_is_not_learned() {
    let home = Home::new("learning-stray-number", SETTINGS);
    let mut engine = home.engine();
    let sentences = ["ぷりずむにせっていしているのに", "がめんにせっていする"];
    let before = sentences.map(|sentence| top(&mut engine, sentence, true));
    assert_eq!(before[0], "プリズムに設定しているのに");
    for way in ["list", "clause", "commit first", "typing on"] {
        engine.reset_learning().unwrap();
        // 「2」だけを覚えていると、句の候補にも「2」が出る
        for _ in 0..2 {
            choose(&mut engine, "に", "2");
        }
        engine.save_learning();
        let reading = "ぷりずむにせってい";
        if way == "list" {
            choose(&mut engine, reading, "プリズム2設定");
        } else if way == "typing on" {
            candidates(&mut engine, reading, false);
            for word in ["プリズム", "2"] {
                let suggestions = engine.append_text("").suggestions;
                let index = suggestions.iter().position(|s| s.text == word).unwrap();
                let offset = suggestions[index].corresponding_count;
                engine.shrink_text(offset, word, i32::try_from(index).unwrap());
            }
            let rest = engine.append_text("").suggestions;
            engine.commit_text(&rest[0].text, 0);
        } else {
            candidates(&mut engine, reading, false);
            let started = engine.edit_clauses(Action::Start, 0);
            let index = started
                .candidates
                .iter()
                .position(|c| c == "プリズム2")
                .unwrap();
            let mut response = engine.edit_clauses(Action::Select, i32::try_from(index).unwrap());
            let text = |response: &shared::proto::EditClausesResponse| -> String {
                response.clauses.iter().map(|c| c.text.as_str()).collect()
            };
            assert_eq!(text(&response), "プリズム2設定");
            while way == "commit first" && response.clauses.len() > 1 {
                response = engine.edit_clauses(Action::CommitFirst, 0);
            }
            engine.commit_text(&text(&response), 0);
        }
        engine.save_learning();
        for word in ["プリズム2", "2設定"] {
            assert!(!stored(&mut engine, &home, word), "{way}: {word}");
        }
        let history = std::fs::read_to_string(home.path().join("history.json")).unwrap_or_default();
        assert!(!history.contains("プリズム2"), "{way}: {history}");
        for (sentence, before) in sentences.iter().zip(&before) {
            assert_eq!(top(&mut engine, sentence, true), *before, "{way}");
        }
    }
}

/// 数で始まる句を覚えていても、ほかの語の後の「に」には使わず、かなに直して確定すると忘れる。
#[test]
fn a_learned_phrase_starting_with_a_number_does_not_replace_a_particle() {
    let home = Home::new("learning-leading-number", SETTINGS);
    let mut engine = home.engine();
    for _ in 0..2 {
        choose(&mut engine, "に", "2");
    }
    engine.save_learning();
    for _ in 0..3 {
        choose(&mut engine, "にせってい", "2設定");
    }
    assert!(stored(&mut engine, &home, "2設定"));
    let sentence = top(&mut engine, "ぷりずむにせってい", true);
    assert_eq!(sentence, "プリズムに設定");
    assert_eq!(top(&mut engine, "にせってい", false), "2設定");
    choose(&mut engine, "にせってい", "に設定");
    assert!(!stored(&mut engine, &home, "2設定"));
    // 文章の続きでは、左の語が分からなくても覚えない
    engine.clear_text();
    engine.forget_left();
    engine.set_context("プリズム", "");
    let found = engine.append_text("にせってい").suggestions;
    let index = found.iter().position(|s| s.text == "2設定").unwrap();
    engine.commit_text("2設定", i32::try_from(index).unwrap());
    assert!(!stored(&mut engine, &home, "2設定"));
}

/// 数を覚えるかは、入力のすぐ左の文章で決める。行の始めと「第」「約」の後の数は覚え、語の後の「に」は覚えない。
#[test]
fn a_number_is_learned_by_the_text_just_before_it() {
    let home = Home::new("learning-number-context", SETTINGS);
    let mut engine = home.engine();
    // 左の文章、この server で先に確定した文字列（空文字列は文字列が分からない確定）、覚えるか
    for (left, committed, learned) in [
        ("", None, true),
        ("設定\r\n", None, true),
        ("設定", None, false),
        ("第", None, true),
        ("これは約", None, true),
        ("予約", None, false),
        ("落第", None, false),
        ("終わり。", None, true),
        ("終わり。", Some("プリズム"), false),
        ("終わり。", Some(""), false),
        ("設定", Some("。"), true),
    ] {
        engine.reset_learning().unwrap();
        choose(&mut engine, "に", "2");
        engine.commit_text("", 0);
        engine.set_context(left, "");
        match committed {
            Some("") => engine.forget_left(),
            Some(text) => engine.commit_text(text, 0),
            None => {}
        }
        let found = engine.append_text("にせってい").suggestions;
        let index = found.iter().position(|s| s.text == "2設定").unwrap();
        engine.commit_text("2設定", i32::try_from(index).unwrap());
        assert_eq!(
            stored(&mut engine, &home, "2設定"),
            learned,
            "{left:?} {committed:?}"
        );
    }
}

/// 数える語の付く数、それだけで選んだ数、辞書に 1 語である語は、保存した後も使う。
#[test]
fn a_number_with_a_counter_is_still_learned() {
    let home = Home::new("learning-counted-number", SETTINGS);
    let mut engine = home.engine();
    let mut failures = Vec::new();
    for (reading, word) in [
        ("に", "2"),
        ("にかい", "2回"),
        ("にかいめ", "2回目"),
        ("ごにん", "5人"),
        ("くじ", "9時"),
        ("にふん", "2分"),
        ("さんこ", "3個"),
        ("にぺーじ", "2ページ"),
        ("しがつ", "4月"),
        ("にばん", "2番"),
        ("さんきろ", "3キロ"),
        ("ごねんまえ", "5年前"),
        ("ちゅうさん", "中3"),
        ("たんさん", "単3"),
    ] {
        engine.reset_learning().unwrap();
        choose(&mut engine, reading, word);
        engine.save_learning();
        engine.clear_text();
        engine.forget_left();
        // 同じ読みの選び直しは学習とは別に残るので、続きのある読みで確かめる
        let suggestions = engine.append_text(&format!("{reading}の")).suggestions;
        if !suggestions
            .iter()
            .any(|s| s.text == format!("{word}の") && s.learned)
        {
            failures.push(format!("{reading}: {word}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
