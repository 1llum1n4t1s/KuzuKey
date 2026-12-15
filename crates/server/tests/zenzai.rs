//! 実モデル（同梱モデル zenz-v3.5-xsmall の GGUF）で Zenzai を通す。環境変数 `KUZUKEY_ZENZ_GGUF` があるときだけ動く。
//! `cargo test -p kuzukey-server --features zenzai-cpu --test zenzai` のように feature を付ける。

#![cfg(feature = "zenzai")]

use std::path::PathBuf;
use std::time::Instant;

use kuzukey_server::engine::{Engine, EnginePaths};

fn engine(zenz: &str, enable: bool) -> Engine {
    let storage = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary");
    let settings = std::env::temp_dir().join(format!("kuzukey-zenzai-test-{enable}.json"));
    let json = format!(r#"{{"zenzai":{{"enable":{enable},"profile":"","backend":"cpu"}}}}"#);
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

fn top(engine: &mut Engine, romaji: &str) -> (Vec<String>, f64) {
    engine.clear_text();
    let start = Instant::now();
    let composing = engine.append_text(romaji);
    let seconds = start.elapsed().as_secs_f64();
    let texts = composing
        .suggestions
        .iter()
        .take(3)
        .map(|s| s.text.clone())
        .collect();
    (texts, seconds)
}

#[test]
fn zenzai_changes_conversion_with_the_real_model() {
    let Ok(zenz) = std::env::var("KUZUKEY_ZENZ_GGUF") else {
        return;
    };
    let mut on = engine(&zenz, true);
    let mut off = engine(&zenz, false);

    let mut differs = false;
    for (romaji, expected) in [
        ("kyouhaiitenkidesune", "今日はいい天気ですね"),
        ("watasinonamaehanakamuradesu", "私の名前は中村です"),
        ("hashiwohashinowatatteiku", "橋を橋の渡っていく"),
    ] {
        let (with_zenzai, seconds) = top(&mut on, romaji);
        let (without_zenzai, _) = top(&mut off, romaji);
        eprintln!("{romaji} {seconds:.3}s on={with_zenzai:?} off={without_zenzai:?}");
        assert_eq!(with_zenzai.first().map(String::as_str), Some(expected));
        // 1 入力ごとの変換は、CPU で人が打つ速さに十分間に合う（余裕を見て 1 秒）
        assert!(seconds < 1.0, "{romaji}: {seconds}s");
        differs |= with_zenzai != without_zenzai;
    }
    // モデルが本当に使われていれば、候補の並びが Zenzai なしと変わる
    assert!(differs);

    // 1 打鍵ずつ打っても、途中の読みで選んだ表記（「いいて」）に固定されない（ADR-032）
    on.clear_text();
    let mut typed = None;
    for key in "kyouhaiitenki".chars() {
        typed = on
            .append_text(&key.to_string())
            .suggestions
            .first()
            .cloned();
    }
    assert_eq!(typed.map(|s| s.text).as_deref(), Some("今日はいい天気"));

    // 英字の直後でも、「ランタイム」の前半だけを「LAN」にしない。語の切れ目どおりの英字は残す（ADR-034）
    for (keys, expected) in [
        ("ranntaimu", "ランタイム"),
        ("ranntaimufuyoudesu", "ランタイム不要です"),
        ("rannkeーburuwotunagu", "LANケーブルをつなぐ"),
        ("eーthiーemudeokanewoorosu", "ATMでお金を下ろす"),
        ("uxinndoー", "ウィンドー"),
        ("kamiwoherasutamenoranntaimu", "紙を減らすためのランタイム"),
        ("uxebuapurinoranntaimu", "ウェブアプリのランタイム"),
    ] {
        on.clear_text();
        on.set_context("インストール時にC++", "");
        let mut typed = None;
        for key in keys.chars() {
            typed = on
                .append_text(&key.to_string())
                .suggestions
                .first()
                .cloned();
        }
        assert_eq!(typed.map(|s| s.text).as_deref(), Some(expected));
    }
}
