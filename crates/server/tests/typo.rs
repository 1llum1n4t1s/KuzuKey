use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use kuzukey_server::engine::Engine;
use shared::proto::edit_clauses_request::Action;

mod common;

fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn engine(enable: bool) -> common::TempEngine {
    let model = std::env::var("KUZUKEY_MODEL").unwrap_or_default();
    let json = format!(
        r#"{{"zenzai":{{"enable":{},"profile":""}},"learning":{{"enable":false}},"input":{{"typo_correction":{enable}}}}}"#,
        !model.is_empty()
    );
    let mut engine = common::Home::new(&format!("typo-test-{enable}"), &json).into_engine(model);
    engine.load_config();
    #[cfg(feature = "zenzai")]
    if let Some(model) = engine.sentence_model() {
        model.wait();
    }
    engine
}

fn typed(engine: &mut Engine, romaji: &str) -> (Vec<String>, f64) {
    engine.clear_text();
    let mut slowest = 0.0_f64;
    let mut top = Vec::new();
    for key in romaji.chars() {
        let start = Instant::now();
        let composing = engine.append_text(&key.to_string());
        slowest = slowest.max(start.elapsed().as_secs_f64());
        top = composing
            .suggestions
            .iter()
            .take(2)
            .map(|s| format!("{}{}", s.text, s.subtext))
            .collect();
    }
    (top, slowest)
}

fn typed_index(engine: &mut Engine, romaji: &str, text: &str) -> i32 {
    let suggestions = romaji
        .chars()
        .map(|key| engine.append_text(&key.to_string()).suggestions)
        .last()
        .unwrap_or_default();
    let index = suggestions.iter().position(|s| s.text == text);
    i32::try_from(index.expect("candidate")).expect("index")
}

fn listed(engine: &mut Engine, romaji: &str, forget: bool) -> Vec<Vec<String>> {
    engine.clear_text();
    romaji
        .chars()
        .map(|key| {
            if forget {
                engine.reload_user_dictionary();
            }
            engine
                .append_text(&key.to_string())
                .suggestions
                .iter()
                .map(|s| format!("{}|{}|{}", s.text, s.subtext, s.note))
                .collect()
        })
        .collect()
}

#[test]
fn remembered_conversions_do_not_change_the_suggestions() {
    let _alone = alone();
    let mut engine = engine(true);
    for romaji in ["arigatpu", "kyouhaiitenkidseune", "kaigkiga", "konnnichha"] {
        let remembered = listed(&mut engine, romaji, false);
        let recomputed = listed(&mut engine, romaji, true);
        assert_eq!(remembered, recomputed, "{romaji}");
    }
}

#[test]
fn reloading_after_a_committed_word_does_not_change_the_suggestions() {
    let _alone = alone();
    let mut engine = engine(true);
    let mut after_commit = |romaji: &str, reload: bool| {
        engine.clear_text();
        let index = typed_index(&mut engine, "ryokouni", "旅行に");
        engine.commit_text("旅行に", index);
        listed(&mut engine, romaji, reload)
    };
    for romaji in ["ikitai", "kaigiga", "hatakewo", "kyounotenki"] {
        let remembered = after_commit(romaji, false);
        let recomputed = after_commit(romaji, true);
        assert_eq!(remembered, recomputed, "{romaji}");
    }
}

#[test]
fn corrects_only_mistyped_input() {
    let _alone = alone();
    let mut on = engine(true);
    let mut off = engine(false);

    for romaji in [
        "kyouhaiitenkidesune",
        "watasinonamaehanakamuradesu",
        "ashitamoyorosikuonegaisimasu",
        "kaigihasanjikarahajimemasu",
        "toukyoutokkyokyokakyoku",
        "sorehachigaitoomoimasu",
        "wwwsugoi",
        "Windows",
    ] {
        assert_eq!(
            typed(&mut on, romaji).0,
            typed(&mut off, romaji).0,
            "{romaji}"
        );
    }

    for (romaji, expected) in [
        ("arigatpu", "ありがとう"),
        ("arigatougozaimsu", "ありがとうございます"),
        ("kyouhaiitenkidseune", "今日はいい天気ですね"),
        ("sumimasne", "すみません"),
        ("otsukaresmadesu", "お疲れ様です"),
        ("konnnichha", "こんにちは"),
        ("konnnicjiha", "こんにちは"),
        ("yorosikuonegaisimsu", "よろしくお願いします"),
    ] {
        let (top, seconds) = typed(&mut on, romaji);
        eprintln!("TYPO {romaji} {seconds:.3}s {top:?}");
        assert!(
            top[0] == expected || top[0] == "おつかれさまです",
            "{romaji}: {top:?}"
        );
        assert_eq!(top[1], typed(&mut off, romaji).0[0], "{romaji}");
    }

    let (top, _) = typed(&mut on, "koーhiー、arigatpu");
    assert!(
        ["コーヒー、ありがとう", "珈琲、ありがとう"].contains(&top[0].as_str()),
        "{top:?}"
    );

    let (top, _) = typed(&mut on, "arigatpuk");
    assert_eq!(top[0], "ありがとうk");
    let composing = on.edit_clauses(Action::Start, 1);
    let clauses: String = composing.clauses.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(clauses, "ありがとうk");

    typed(&mut on, "arigatpu");
    on.edit_clauses(Action::Start, 1);
    let inserted = on.insert_into_clause("a");
    let reading: String = inserted
        .clauses
        .iter()
        .map(|c| c.reading.as_str())
        .collect();
    assert_eq!(reading, "ありがとうあ");

    for romaji in ["google", "iphone"] {
        assert_eq!(
            typed(&mut on, romaji).0,
            typed(&mut off, romaji).0,
            "{romaji}"
        );
    }

    let (top, _) = typed(&mut on, "arigtougozaimsu");
    assert_eq!(top[0], "ありがとうございます");
    let (top, _) = typed(&mut on, "kaigihasnjikarahajimemasu");
    assert!(
        top[0].starts_with("会議は")
            && top[0].ends_with("から始めます")
            && !top[0].contains("判事"),
        "{top:?}"
    );
    assert_eq!(top[1], typed(&mut off, "kaigihasnjikarahajimemasu").0[0]);

    for (romaji, expected) in [
        ("arigatoi", "ありがとう"),
        ("benkyuo", "勉強"),
        ("wataahiha", "私は|わたしは"),
        ("wakariyasuti", "わかりやすい"),
    ] {
        let (top, _) = typed(&mut on, romaji);
        assert!(
            expected.split('|').any(|text| text == top[0]),
            "{romaji}: {top:?}"
        );
        assert_eq!(top[1], typed(&mut off, romaji).0[0], "{romaji}");
    }
    for (romaji, expected) in [
        ("konnichiha", "こんにちは"),
        ("tanakasannikiitemimasu", "田中さんに聞いてみます"),
    ] {
        let (top, _) = typed(&mut on, romaji);
        assert!(top.contains(&expected.to_string()), "{romaji}: {top:?}");
        assert_eq!(top[0], typed(&mut off, romaji).0[0], "{romaji}");
    }
    let composing = {
        typed(&mut on, "benkyuo");
        on.edit_clauses(Action::Start, 1)
    };
    let clauses: String = composing.clauses.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(clauses, "勉強");

    for romaji in [
        "ashitaikimasi",
        "arigatougozaimasi",
        "otsukaresamadesi",
        "kikasetemorattemasi",
        "ookuboritsugu",
        "tokugawaieyasu",
        "shimazuyoshihisa",
        "kyoutonoarashiyama",
    ] {
        assert_eq!(
            typed(&mut on, romaji).0,
            typed(&mut off, romaji).0,
            "{romaji}"
        );
    }

    typed(&mut on, "kyouhaiitenkidseune");
    let composing = on.edit_clauses(Action::Start, 1);
    let clauses: Vec<String> = composing.clauses.iter().map(|c| c.text.clone()).collect();
    assert_eq!(clauses.concat(), "今日はいい天気ですね");
}

#[test]
fn learned_words_do_not_correct_correct_input() {
    let _alone = alone();
    let directory =
        std::env::temp_dir().join(format!("kuzukey-typo-learned-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let settings = directory.join("settings.json");
    std::fs::write(
        &settings,
        r#"{"zenzai":{"enable":false},"learning":{"enable":true,"threshold":1},"input":{"typo_correction":true}}"#,
    )
    .unwrap();
    let mut engine = Engine::new(common::paths("", Some(settings))).unwrap();
    engine.load_config();

    for _ in 0..5 {
        engine.clear_text();
        let composing = engine.append_text("foto");
        let index = composing
            .suggestions
            .iter()
            .position(|s| s.text == "フォト")
            .expect("フォト の候補");
        engine.commit_text("フォト", i32::try_from(index).unwrap());
    }
    engine.save_learning();

    let (top, _) = typed(&mut engine, "gotoni");
    assert!(top[0] == "ごとに" && top[1] != "フォトに", "{top:?}");

    drop(engine);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn a_forgotten_word_does_not_come_back_from_the_corrections() {
    let _alone = alone();
    let home = common::Home::new("typo-forget", r#"{"learning":{"enable":true}}"#);
    let mut engine = home.engine();
    engine.load_config();
    let type_keys = |engine: &mut Engine, keys: &str| {
        engine.clear_text();
        engine.forget_left();
        let mut suggestions = Vec::new();
        for key in keys.chars() {
            suggestions = engine.append_text(&key.to_string()).suggestions;
        }
        suggestions
    };
    for _ in 0..3 {
        let shown = type_keys(&mut engine, "kanji");
        let index = shown.iter().position(|s| s.text == "幹事").unwrap();
        engine.commit_text("幹事", i32::try_from(index).unwrap());
    }

    let shown = type_keys(&mut engine, "kznji");
    let index = shown
        .iter()
        .position(|s| s.text == "幹事" && s.learned)
        .unwrap_or_else(|| panic!("{shown:?}"));
    assert!(engine
        .forget_candidate(i32::try_from(index).unwrap(), "幹事")
        .unwrap());
    let shown = engine.append_text("k").suggestions;
    assert!(shown.iter().all(|s| !s.learned), "{shown:?}");
}
