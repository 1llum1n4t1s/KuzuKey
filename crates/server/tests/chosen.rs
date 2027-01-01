//! 選び直した 1 文節の表記を先頭に出すことと、日付の候補。同梱する辞書を使う。
//! `KUZUKEY_MODEL` にモデルを指定し、`zenzai-cpu` の機能を付けると、Zenzai ありで確かめる。

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

use kuzukey_server::engine::Engine;
use shared::proto::edit_clauses_request::Action;
use shared::proto::Suggestion;

mod common;

use common::{Home, TempEngine};

fn engine(name: &str) -> TempEngine {
    engine_with_choices(name, "")
}

/// `choices` は choices.json の中身（空なら置かない）。エンジンの記憶は無い。
fn engine_with_choices(name: &str, choices: &str) -> TempEngine {
    let model = std::env::var("KUZUKEY_MODEL").unwrap_or_default();
    let settings = format!(
        r#"{{"zenzai":{{"enable":{},"profile":"","backend":"cpu"}},"learning":{{"enable":true,"threshold":1,"record_corrections":true}}}}"#,
        !model.is_empty()
    );
    let home = Home::new(name, &settings);
    if !choices.is_empty() {
        std::fs::create_dir_all(home.path().join("learning")).unwrap();
        std::fs::write(home.path().join("learning/choices.json"), choices).unwrap();
    }
    let mut engine = home.into_engine(model);
    engine.load_config();
    engine
}

fn typed(engine: &mut Engine, reading: &str) -> Vec<Suggestion> {
    engine.clear_text();
    engine.forget_left();
    engine.set_context("", "");
    engine.commit_text("", 0);
    let mut suggestions = Vec::new();
    for c in reading.chars() {
        suggestions = engine.append_text(&c.to_string()).suggestions;
    }
    suggestions
}

fn position(suggestions: &[Suggestion], text: &str) -> i32 {
    let at = suggestions
        .iter()
        .position(|s| s.text == text && s.subtext.is_empty());
    let at = at.unwrap_or_else(|| {
        let texts: Vec<_> = suggestions.iter().map(|s| &s.text).collect();
        panic!("{text} が無い: {texts:?}")
    });
    i32::try_from(at).unwrap()
}

/// 一覧から `word` を選んで確定する。
fn choose(engine: &mut Engine, reading: &str, word: &str) {
    let suggestions = typed(engine, reading);
    engine.commit_text(word, position(&suggestions, word));
}

fn clause_text(engine: &mut Engine, keep_shown: bool) -> String {
    let response = engine.edit_clauses(Action::Start, i32::from(keep_shown));
    response.clauses.iter().map(|c| c.text.as_str()).collect()
}

/// Space で変換して、文節の一覧から `word` を選んで確定する。
fn choose_in_clause(engine: &mut Engine, reading: &str, word: &str) {
    typed(engine, reading);
    let response = engine.edit_clauses(Action::Start, 1);
    let at = response.candidates.iter().position(|text| text == word);
    let at = at.unwrap_or_else(|| panic!("{word} が無い: {:?}", response.candidates));
    engine.edit_clauses(Action::Select, i32::try_from(at).unwrap());
    engine.commit_text(word, 0);
}

#[test]
fn a_corrected_word_leads_after_it_is_saved() {
    let mut engine = engine("chosen-leads");
    for (reading, word, other) in [
        ("はし", "箸", "橋"),
        ("ぶん", "文", "分"),
        ("いじょう", "異常", "以上"),
        ("からだ", "身体", "体"),
    ] {
        for in_clause in [false, true] {
            engine.reset_learning().unwrap();
            let first = typed(&mut engine, reading)[0].text.clone();
            let word = if first == word { other } else { word };
            for _ in 0..3 {
                choose(&mut engine, reading, &first);
            }
            if in_clause {
                choose_in_clause(&mut engine, reading, word);
            } else {
                choose(&mut engine, reading, word);
            }
            engine.save_learning();
            let suggestions = typed(&mut engine, reading);
            assert_eq!(suggestions[0].text, word, "in_clause={in_clause}");
            assert!(suggestions[0].learned);
            assert_eq!(
                suggestions.iter().filter(|s| s.text == word).count(),
                1,
                "{word}"
            );
            for keep_shown in [false, true] {
                typed(&mut engine, reading);
                assert_eq!(clause_text(&mut engine, keep_shown), word);
            }
            choose(&mut engine, reading, &first);
            engine.save_learning();
            assert!(!saved_choices(&engine).contains(word));
        }
    }
}

fn saved_choices(engine: &TempEngine) -> String {
    std::fs::read_to_string(engine.home.path().join("learning/choices.json")).unwrap_or_default()
}

#[test]
fn only_a_correction_of_the_whole_reading_is_kept() {
    let mut engine = engine("chosen-only");
    let first = typed(&mut engine, "きかい")[0].text.clone();
    choose(&mut engine, "きかい", &first);
    let suggestions = typed(&mut engine, "きかいをつかう");
    let other = suggestions[1].text.clone();
    engine.commit_text(&other, 1);
    engine.set_client(true, true);
    let suggestions = typed(&mut engine, "はし");
    let other = suggestions
        .iter()
        .find(|s| ["橋", "箸", "端"].contains(&s.text.as_str()) && s.text != suggestions[0].text)
        .unwrap()
        .text
        .clone();
    engine.commit_text(&other, position(&suggestions, &other));
    engine.save_learning();
    assert_eq!(saved_choices(&engine), "");
}

#[test]
fn a_forgotten_choice_no_longer_leads() {
    let mut engine = engine("chosen-forgotten");
    let first = typed(&mut engine, "はし")[0].text.clone();
    let word = if first == "箸" { "橋" } else { "箸" };
    choose(&mut engine, "はし", word);
    engine.save_learning();
    assert_eq!(typed(&mut engine, "はし")[0].text, word);
    assert!(engine.forget_candidate(0, word).unwrap());
    engine.save_learning();
    assert_eq!(typed(&mut engine, "はし")[0].text, first);
}

/// エンジンの記憶が古くなって消え、選び直した表記だけが残っていても、どの一覧からも忘れられる。
#[test]
fn a_choice_without_the_memory_can_be_forgotten() {
    for (typed_keys, reading, word) in [
        ("はし", "はし", "箸"),
        ("kikan", "きかん", "器官"),
        ("りんご", "りんご", "リンゴ"),
    ] {
        for in_clause in [false, true] {
            let choices = format!(r#"[["{reading}","{word}",2]]"#);
            let mut engine = engine_with_choices("chosen-only-choice", &choices);
            let suggestions = typed(&mut engine, typed_keys);
            assert_eq!(suggestions[0].text, word);
            let (index, learned) = if in_clause {
                let response = engine.edit_clauses(Action::Start, 1);
                let index = response.candidates.iter().position(|text| text == word);
                (index.unwrap(), response.learned)
            } else {
                (0, suggestions.iter().map(|s| s.learned).collect())
            };
            assert!(learned[index], "{word} in_clause={in_clause}");
            let index = i32::try_from(index).unwrap();
            assert!(engine.forget_candidate(index, word).unwrap());
            assert!(!engine.learned_marks(index, word)[index as usize]);
            engine.save_learning();
            assert!(!saved_choices(&engine).contains(word));
        }
    }
}

/// 語の後の「に」を「2」にした確定は残さず、文の始めで選んだ「2」も語の後では使わない。
#[test]
fn a_number_chosen_for_a_particle_does_not_lead_after_a_word() {
    let mut engine = engine("chosen-stray");
    for way in ["list", "clause", "typing on"] {
        typed(&mut engine, "");
        engine.set_context("プリズム", "");
        let suggestions = engine.append_text("に").suggestions;
        assert_ne!(suggestions[0].text, "2");
        let index = position(&suggestions, "2");
        if way == "clause" {
            let response = engine.edit_clauses(Action::Start, 1);
            let at = response.candidates.iter().position(|text| text == "2");
            engine.edit_clauses(Action::Select, i32::try_from(at.unwrap()).unwrap());
            engine.commit_text("2", 0);
        } else if way == "typing on" {
            let count = suggestions[usize::try_from(index).unwrap()].corresponding_count;
            engine.shrink_text(count, "2", index);
            engine.commit_text("", 0);
        } else {
            engine.commit_text("2", index);
        }
        engine.save_learning();
        assert_eq!(saved_choices(&engine), "", "{way}");
    }
    let mut engine = engine_with_choices("chosen-stray-kept", r#"[["に","2",1]]"#);
    assert_eq!(typed(&mut engine, "に")[0].text, "2");
    typed(&mut engine, "");
    engine.set_context("プリズム", "");
    assert_ne!(engine.append_text("に").suggestions[0].text, "2");
}

fn today() -> (i64, i64, i64) {
    shared::log::local_date()
}

/// `test` を今日の日付で行う。途中で日付が変わった回は、成否を見ずにやり直す。
fn on_one_day(test: impl Fn((i64, i64, i64))) {
    loop {
        let day = today();
        let result = catch_unwind(AssertUnwindSafe(|| test(day)));
        if today() == day {
            if let Err(panic) = result {
                resume_unwind(panic);
            }
            return;
        }
    }
}

#[test]
fn dates_are_listed_for_the_words_of_days_and_years() {
    on_one_day(check_listed_dates);
}

fn check_listed_dates((year, month, day): (i64, i64, i64)) {
    let mut engine = engine("dates");
    let dates = [
        format!("{year}/{month}/{day}"),
        format!("{year}年{month}月{day}日"),
        format!("令和{}年{month}月{day}日", year - 2018),
    ];
    let years = [format!("{year}年"), format!("令和{}年", year - 2018)];
    for (reading, expected) in [("きょう", &dates[..]), ("ことし", &years[..])] {
        let suggestions = typed(&mut engine, reading);
        assert!(!expected.contains(&suggestions[0].text));
        let listed: Vec<_> = suggestions[2..2 + expected.len()]
            .iter()
            .map(|s| s.text.clone())
            .collect();
        assert_eq!(listed, expected);
        let response = engine.edit_clauses(Action::Start, 1);
        assert!(!expected.contains(&response.clauses[0].text));
        assert_eq!(response.candidates[2..2 + expected.len()], *expected);
    }
}

#[test]
fn a_date_is_not_learned() {
    on_one_day(check_a_date_is_not_learned);
}

fn check_a_date_is_not_learned((year, month, day): (i64, i64, i64)) {
    let mut engine = engine("dates-learned");
    let date = format!("{year}年{month}月{day}日");
    let first = typed(&mut engine, "きょう")[0].text.clone();
    choose(&mut engine, "きょう", &date);
    choose_in_clause(&mut engine, "きょう", &date);
    let suggestions = typed(&mut engine, "きょう");
    let at = usize::try_from(position(&suggestions, &date)).unwrap();
    engine.shrink_text(suggestions[at].corresponding_count, &date, at as i32);
    engine.commit_text("", 0);
    engine.save_learning();
    assert_eq!(typed(&mut engine, "きょう")[0].text, first);
    for file in ["history.json", "corrections.jsonl", "learning/choices.json"] {
        let saved = std::fs::read_to_string(engine.home.path().join(file)).unwrap_or_default();
        assert!(!saved.contains(&date), "{file}: {saved}");
    }
}

/// 選び直した表記は、前後の文章のある文と、読みの違う入力の変換を変えない。
#[test]
fn a_choice_does_not_change_longer_readings() {
    let mut engine = engine("chosen-longer");
    let sentence = "はしをわたってがっこうにいく";
    let before = typed(&mut engine, sentence)[0].text.clone();
    let first = typed(&mut engine, "はし")[0].text.clone();
    let word = if first == "端" { "橋" } else { "端" };
    choose(&mut engine, "はし", word);
    engine.save_learning();
    assert_eq!(typed(&mut engine, "はし")[0].text, word);
    assert_eq!(typed(&mut engine, sentence)[0].text, before);
}

#[test]
fn a_reading_ending_in_a_pending_n_is_the_same_reading() {
    let mut engine = engine("chosen-pending");
    let first = typed(&mut engine, "kikan")[0].text.clone();
    let word = if first == "帰還" {
        "機関"
    } else {
        "帰還"
    };
    choose(&mut engine, "kikan", word);
    engine.save_learning();
    for keys in ["kikan", "kikann", "きかん"] {
        assert_eq!(typed(&mut engine, keys)[0].text, word, "{keys}");
        for keep_shown in [false, true] {
            typed(&mut engine, keys);
            assert_eq!(clause_text(&mut engine, keep_shown), word, "{keys}");
        }
    }
}

#[test]
fn a_choice_with_digits_follows_the_typed_width() {
    let mut engine = engine("chosen-digits");
    let first = typed(&mut engine, "3かい")[0].text.clone();
    let word = if first == "3階" { "3回" } else { "3階" };
    let wide = word.replace('3', "３");
    choose(&mut engine, "3かい", word);
    engine.save_learning();
    assert_eq!(typed(&mut engine, "3かい")[0].text, word);
    assert_eq!(typed(&mut engine, "３かい")[0].text, wide);
    assert_eq!(clause_text(&mut engine, true), wide);
    assert!(engine.forget_candidate(0, &wide).unwrap());
    engine.save_learning();
    assert!(!saved_choices(&engine).contains(word));
}

#[test]
fn forgetting_a_history_item_forgets_the_choice() {
    let mut engine = engine("chosen-history");
    let word = "伊東さん";
    choose_in_clause(&mut engine, "いとうさん", word);
    engine.save_learning();
    assert!(saved_choices(&engine).contains(word));
    engine.set_client(true, false);
    let index = position(&typed(&mut engine, "いとう"), word);
    assert!(engine.forget_candidate(index, word).unwrap());
    engine.save_learning();
    assert!(!saved_choices(&engine).contains(word));
}

#[test]
fn a_date_committed_before_the_rest_is_not_a_correction() {
    on_one_day(check_a_date_committed_before_the_rest);
}

fn check_a_date_committed_before_the_rest((year, month, day): (i64, i64, i64)) {
    let mut engine = engine("dates-clause");
    typed(&mut engine, "きょうとうきょうにいく");
    let mut response = engine.edit_clauses(Action::Start, 1);
    while response.clauses[0].reading.chars().count() > 3 {
        response = engine.edit_clauses(Action::Resize, -1);
    }
    while response.clauses[0].reading.chars().count() < 3 {
        response = engine.edit_clauses(Action::Resize, 1);
    }
    let date = format!("{year}/{month}/{day}");
    let at = response.candidates.iter().position(|text| *text == date);
    engine.edit_clauses(Action::Select, i32::try_from(at.unwrap()).unwrap());
    let rest = engine.edit_clauses(Action::CommitFirst, 0);
    let text: String = rest.clauses.iter().map(|c| c.text.as_str()).collect();
    assert!(!text.contains(&date));
    engine.commit_text(&text, 0);
    let records = std::fs::read_to_string(engine.home.path().join("corrections.jsonl"));
    assert!(!records.unwrap_or_default().contains(&date));
}

#[test]
fn dates_are_listed_while_the_last_n_is_pending() {
    on_one_day(check_dates_while_the_last_n_is_pending);
}

fn check_dates_while_the_last_n_is_pending(today: (i64, i64, i64)) {
    let mut engine = engine("dates-pending");
    let year = format!("{}年", today.0 + 1);
    let suggestions = typed(&mut engine, "rainen");
    let at = position(&suggestions, &year);
    let response = engine.edit_clauses(Action::Start, 1);
    assert!(response.candidates.contains(&year));
    choose_in_clause(&mut engine, "rainen", &year);
    typed(&mut engine, "rainen");
    engine.commit_text(&year, at);
    engine.save_learning();
    for file in ["history.json", "corrections.jsonl"] {
        let saved = std::fs::read_to_string(engine.home.path().join(file)).unwrap_or_default();
        assert!(!saved.contains(&year), "{file}: {saved}");
    }
}

#[test]
fn a_prediction_with_digits_is_not_a_date() {
    let mut engine = engine("dates-prediction");
    let reading = "きょうは10じにあつまる";
    let text = typed(&mut engine, reading)[0].text.clone();
    assert!(text.contains("10"), "{text}");
    engine.commit_text(&text, 0);
    engine.set_client(true, false);
    let index = position(&typed(&mut engine, "きょう"), &text);
    engine.commit_text(&text, index);
    engine.save_learning();
    let count = || {
        let saved = std::fs::read(engine.home.path().join("history.json")).unwrap();
        let entries: Vec<(String, String, u32)> = serde_json::from_slice(&saved).unwrap();
        entries
            .into_iter()
            .find(|(_, word, _)| *word == text)
            .unwrap()
            .2
    };
    assert_eq!(count(), 2);
}

/// 英字の幅を選び直すと、次からその幅が先頭に出る。忘れさせると、元に戻る。
#[test]
fn the_chosen_letter_width_leads() {
    let mut engine = engine("chosen-letter-width");
    for (reading, first, word) in [("www", "ｗｗｗ", "www"), ("pc", "pc", "ｐｃ")] {
        assert_eq!(typed(&mut engine, reading)[0].text, first);
        choose(&mut engine, reading, word);
        engine.save_learning();
        let suggestions = typed(&mut engine, reading);
        assert_eq!(suggestions[0].text, word);
        assert!(suggestions.iter().any(|s| s.text == first), "{reading}");
        assert!(engine.forget_candidate(0, word).unwrap());
        assert_eq!(typed(&mut engine, reading)[0].text, first);
    }
}
