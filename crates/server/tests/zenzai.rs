//! 実モデル（同梱モデル zenz-v3.2-small の GGUF）で Zenzai を通す。環境変数 `KUZUKEY_ZENZ_GGUF` があるときだけ動く。
//! `cargo test -p kuzukey-server --features zenzai-cpu --test zenzai` のように feature を付ける。

#![cfg(feature = "zenzai")]

use std::time::Instant;

use kuzukey_server::engine::Engine;
use shared::proto::edit_clauses_request::Action;

mod common;

fn engine(zenz: &str, enable: bool) -> Engine {
    let settings = std::env::temp_dir().join(format!("kuzukey-zenzai-test-{enable}.json"));
    let json = format!(r#"{{"zenzai":{{"enable":{enable},"profile":"","backend":"cpu"}}}}"#);
    std::fs::write(&settings, json).unwrap();
    let mut engine = Engine::new(common::paths(zenz, Some(settings))).unwrap();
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

    for (romaji, expected) in [
        ("kyouhaiitenkidesune", "今日はいい天気ですね"),
        ("watasinonamaehanakamuradesu", "私の名前は中村です"),
        ("hashiwohashinowatatteiku", "橋を橋の渡っていく"),
    ] {
        let (with_zenzai, seconds) = top(&mut on, romaji);
        eprintln!("{romaji} {seconds:.3}s {with_zenzai:?}");
        assert_eq!(with_zenzai.first().map(String::as_str), Some(expected));
        // 1 入力ごとの変換は、CPU で人が打つ速さに十分間に合う（余裕を見て 1 秒）
        assert!(seconds < 1.0, "{romaji}: {seconds}s");
    }
    // モデルが本当に使われていれば、候補の並びが Zenzai なしと変わる
    let homophones = "kisyanokisyagakisyadekisyasita";
    assert_ne!(top(&mut on, homophones).0, top(&mut off, homophones).0);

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
        // 「かみ」の同音の選び分けはモデル次第で、ここで見るのは「ランタイム」
        (
            "kamiwoherasutamenoranntaimu",
            "紙を減らすためのランタイム|上を減らすためのランタイム",
        ),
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
        let typed = typed.map(|s| s.text).unwrap_or_default();
        assert!(
            expected.split('|').any(|text| text == typed),
            "{keys}: {typed}"
        );
    }
}

/// モデルが選んだ先頭の候補と合わない区切りの文も、候補に残る。
#[test]
fn keeps_sentences_the_model_did_not_choose() {
    let Ok(zenz) = std::env::var("KUZUKEY_ZENZ_GGUF") else {
        return;
    };
    let mut engine = engine(&zenz, true);
    for (romaji, expected) in [
        ("toukatuyosugite", "透過強すぎて"),
        ("kasanakunatta", "傘無くなった"),
    ] {
        engine.clear_text();
        let suggestions = engine.append_text(romaji).suggestions;
        let at = suggestions.iter().position(|s| s.text == expected);
        assert!(at.is_some_and(|at| at > 0), "{romaji}: {at:?}");
    }
}

/// モデルが短い語をつないだカタカナの語も、辞書に 1 語としてあれば 1 つの文節にして、その表記を選べる。
#[test]
fn joins_katakana_clauses_that_make_one_word() {
    let Ok(zenz) = std::env::var("KUZUKEY_ZENZ_GGUF") else {
        return;
    };
    let mut engine = engine(&zenz, true);
    for (keys, expected) in [
        ("aーkureidaーsu", "ARC Raiders"),
        ("whoーdoggusu", "WARDOGS"),
        ("whoーdoggusuwokau", "WARDOGSを"),
    ] {
        engine.clear_text();
        let mut shown = String::new();
        for key in keys.chars() {
            let typed = engine.append_text(&key.to_string());
            shown = typed.suggestions[0].text.clone();
        }
        let response = engine.edit_clauses(Action::Start, 1);
        let text: String = response.clauses.iter().map(|c| c.text.as_str()).collect();
        eprintln!("{shown} {:?} {:?}", response.clauses, response.candidates);
        assert_eq!(text, shown);
        assert!(
            response.candidates.iter().any(|text| text == expected),
            "{keys}"
        );
    }
}

/// 推論を使い切った下書きが、辞書の 1 語を途中からカタカナや英字にしない。改行の後も同じ。
#[test]
fn keeps_a_dictionary_word_the_model_only_split() {
    let Ok(zenz) = std::env::var("KUZUKEY_ZENZ_GGUF") else {
        return;
    };
    for context in ["", "AAAAA", "AAAAA\r\n", "\r\n"] {
        let mut engine = engine(&zenz, true);
        engine.set_context(context, "");
        let (texts, _) = top(&mut engine, "keigu");
        assert_eq!(
            texts.first().map(String::as_str),
            Some("敬具"),
            "{context:?}"
        );
    }
}
