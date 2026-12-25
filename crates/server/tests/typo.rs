//! 打ち間違いの補正を、実際の辞書で通す。`KUZUKEY_ZENZ_GGUF` があれば Zenzai ありで確かめる。

use std::time::Instant;

use kuzukey_server::engine::Engine;
use shared::proto::edit_clauses_request::Action;

mod common;

fn engine(enable: bool) -> common::TempEngine {
    let zenz = std::env::var("KUZUKEY_ZENZ_GGUF").unwrap_or_default();
    let json = format!(
        r#"{{"zenzai":{{"enable":{},"profile":"","backend":"cpu"}},"learning":{{"enable":false}},"input":{{"typo_correction":{enable}}}}}"#,
        !zenz.is_empty()
    );
    let mut engine = common::Home::new(&format!("typo-test-{enable}"), &json).into_engine(zenz);
    engine.load_config();
    engine
}

/// 1 字ずつ打ち、先頭 2 件と、いちばん遅かった打鍵の秒数を返す。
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

/// 1 字ずつ打ち、打鍵ごとの候補の一覧（文字列と残り）を返す。`forget` なら、打つたびに覚えた変換を捨てる。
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
    let mut engine = engine(true);
    for romaji in ["arigatpu", "kyouhaiitenkidseune", "kaigkiga", "konnnichha"] {
        let remembered = listed(&mut engine, romaji, false);
        let recomputed = listed(&mut engine, romaji, true);
        assert_eq!(remembered, recomputed, "{romaji}");
    }
}

#[test]
fn corrects_only_mistyped_input() {
    let mut on = engine(true);
    let mut off = engine(false);

    // 正しい入力と、英単語・笑いは変わらない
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

    // 1 か所の打ち間違いは、直した候補を先頭に出す。打ったとおりの候補も残る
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
        // Zenzai なしでは、かなが先頭になる語がある
        assert!(
            top[0] == expected || top[0] == "おつかれさまです",
            "{romaji}: {top:?}"
        );
        assert_eq!(top[1], typed(&mut off, romaji).0[0], "{romaji}");
    }

    // 長音などの全角の打鍵より後の打ち間違いも直す
    let (top, _) = typed(&mut on, "koーhiー、arigatpu");
    assert_eq!(top[0], "コーヒー、ありがとう");

    // 打ちかけの子音は、直した候補でも残る
    let (top, _) = typed(&mut on, "arigatpuk");
    assert_eq!(top[0], "ありがとうk");
    let composing = on.edit_clauses(Action::Start, 1);
    let clauses: String = composing.clauses.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(clauses, "ありがとうk");

    // 直した読みで区切った後の打ち足しは、直す前の英字を戻さない（字数は同じ）
    typed(&mut on, "arigatpu");
    on.edit_clauses(Action::Start, 1);
    let inserted = on.insert_into_clause("a");
    let reading: String = inserted
        .clauses
        .iter()
        .map(|c| c.reading.as_str())
        .collect();
    assert_eq!(reading, "ありがとうあ");

    // 直せないもの（英単語）は、打ったとおりの候補のまま
    for romaji in ["google", "iphone"] {
        assert_eq!(
            typed(&mut on, romaji).0,
            typed(&mut off, romaji).0,
            "{romaji}"
        );
    }

    // 読みの選び方を長さで補正する（短い読みに偏って「会議判事から」にならない）。英字が 2 か所に残る
    // 入力も、1 か所ずつ直す
    // （「hasnji」は「さんじ」「しんじ」のどちらにもなるので、辞書の点数が高いほうを先頭にする）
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

    // 全部かなになる打ち間違いは、打ったとおりの変換より辞書の点数が十分よいときだけ直す。確かなものは先頭に、
    // 補正の説明を添えて出す。そうでなければ 2 番目に出す（打ったとおりの先頭は変えない）
    for (romaji, expected) in [
        ("arigatoi", "ありがとう"),
        ("benkyuo", "勉強"),
        ("wataahiha", "私は"),
        // 前の打鍵で探し終えた範囲の外で、最後の語の読みを打ち間違えたもの
        ("wakariyasuti", "わかりやすい"),
    ] {
        let (top, _) = typed(&mut on, romaji);
        assert_eq!(top[0], expected, "{romaji}: {top:?}");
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

    // 文末の「ました」の打ちかけ（「しまし」）や、辞書にめずらしい語は、直さない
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

    // 補正した候補を出した状態の Space は、直した読みで文節に分ける
    typed(&mut on, "kyouhaiitenkidseune");
    let composing = on.edit_clauses(Action::Start, 1);
    let clauses: Vec<String> = composing.clauses.iter().map(|c| c.text.clone()).collect();
    assert_eq!(clauses.concat(), "今日はいい天気ですね");
}

/// よく使う語（「フォト」）を覚えても、打鍵が 1 つ違いの正しい入力（「ごとに」）は直さない。
#[test]
fn learned_words_do_not_correct_correct_input() {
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
    // 直した候補は、先頭にも 2 番目にも出さない
    assert!(top[0] == "ごとに" && top[1] != "フォトに", "{top:?}");

    drop(engine);
    std::fs::remove_dir_all(&directory).unwrap();
}

#[test]
fn a_forgotten_word_does_not_come_back_from_the_corrections() {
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

    // 直した読み（かんじ）の変換を覚えた後で忘れ、読みの変わらない子音を足す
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
