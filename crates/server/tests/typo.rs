//! 打ち間違いの補正を、実際の辞書で通す。`KUZUKEY_ZENZ_GGUF` があれば Zenzai ありで確かめる。

use std::path::PathBuf;
use std::time::Instant;

use kuzukey_server::engine::{Engine, EnginePaths};
use shared::proto::edit_clauses_request::Action;

fn engine(enable: bool) -> Engine {
    let storage = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary");
    let zenz = std::env::var("KUZUKEY_ZENZ_GGUF").unwrap_or_default();
    let settings = std::env::temp_dir().join(format!("kuzukey-typo-test-{enable}.json"));
    let json = format!(
        r#"{{"zenzai":{{"enable":{},"profile":"","backend":"cpu"}},"learning":{{"enable":false}},"input":{{"typo_correction":{enable}}}}}"#,
        !zenz.is_empty()
    );
    std::fs::write(&settings, json).unwrap();
    let mut engine = Engine::new(EnginePaths {
        dictionary_directory: storage.join("azooKey_dictionary_storage/Dictionary"),
        emoji_dictionary_file: storage
            .join("azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E15.1.txt"),
        zenzai_weight_file: PathBuf::from(zenz),
        settings_file: Some(settings),
    })
    .unwrap();
    engine.load_config();
    engine
}

/// 1 字ずつ打ち、先頭 2 件と、いちばん遅かった打鍵の秒数を返す。
fn typed(engine: &mut Engine, romaji: &str) -> (Vec<String>, f64) {
    engine.clear_text();
    let mut slowest = 0.0_f64;
    let mut top = Vec::new();
    for index in 0..romaji.len() {
        let start = Instant::now();
        let composing = engine.append_text(&romaji[index..index + 1]);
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
        "tokyotokkyokyokakyoku",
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
        ("kyouhaiitnekidesune", "今日はいい天気ですね"),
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

    // 補正した候補を出した状態の Space は、直した読みで文節に分ける
    typed(&mut on, "kyouhaiitnekidesune");
    let composing = on.edit_clauses(Action::Start, 1);
    let clauses: Vec<String> = composing.clauses.iter().map(|c| c.text.clone()).collect();
    assert_eq!(clauses.concat(), "今日はいい天気ですね");
}
