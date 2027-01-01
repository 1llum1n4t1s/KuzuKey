//! 実モデル（Mitsume）でニューラル変換を通す。環境変数 `KUZUKEY_MODEL` にモデルを指定して
//! `cargo test -p kuzukey-server --features zenzai-cpu --test zenzai -- --ignored` のように流す。

#![cfg(feature = "zenzai")]

use std::time::Instant;

use kana_kanji_converter::conversion_algorithms::zenzai::conversion_count;
use kuzukey_server::engine::Engine;
use shared::proto::edit_clauses_request::Action;

mod common;

fn engine(model: &str, enable: bool) -> common::TempEngine {
    let json = format!(r#"{{"zenzai":{{"enable":{enable},"profile":"","backend":"cpu"}}}}"#);
    let mut engine = common::Home::new(&format!("zenzai-test-{enable}"), &json).into_engine(model);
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
#[ignore = "ニューラル変換のモデルが要る"]
fn zenzai_changes_conversion_with_the_real_model() {
    let model = std::env::var("KUZUKEY_MODEL").expect("KUZUKEY_MODEL");
    let mut on = engine(&model, true);
    let mut off = engine(&model, false);

    for (romaji, expected) in [
        ("kyouhaiitenkidesune", "今日はいい天気ですね"),
        ("watasinonamaehanakamuradesu", "私の名前は中村です"),
        ("hashiwohashinowatatteiku", "橋を橋の渡っていく"),
    ] {
        let (with_zenzai, seconds) = top(&mut on, romaji);
        eprintln!("{romaji} {seconds:.3}s {with_zenzai:?}");
        assert_eq!(with_zenzai.first().map(String::as_str), Some(expected));
        assert!(seconds < 1.0, "{romaji}: {seconds}s");
    }
    let homophones = "kisyanokisyagakisyadekisyasita";
    assert_ne!(top(&mut on, homophones).0, top(&mut off, homophones).0);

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

    for (keys, expected) in [
        ("ranntaimu", "ランタイム"),
        ("ranntaimufuyoudesu", "ランタイム不要です"),
        (
            "rannkeーburuwotunagu",
            "LANケーブルをつなぐ|LANケーブルを繋ぐ",
        ),
        ("eーthiーemudeokanewohikidasu", "ATMでお金を引き出す"),
        ("uxinndoー", "ウィンドー"),
        (
            "yousiwoherasutamenoranntaimu",
            "用紙を減らすためのランタイム",
        ),
        (
            "uxebuapurinoranntaimu",
            "ウェブアプリのランタイム|Webアプリのランタイム",
        ),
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

#[test]
#[ignore = "ニューラル変換のモデルが要る"]
fn typing_picks_the_homophone_that_fits_the_left_text() {
    let model = std::env::var("KUZUKEY_MODEL").expect("KUZUKEY_MODEL");
    let mut engine = engine(&model, true);
    engine.sentence_model().unwrap().wait();
    for (left, reading, expected) in [
        ("入れたばかりのお茶は", "あつい", "熱い"),
        ("今年の夏はとても", "あつい", "暑い"),
        ("試験の問題に", "かいとうする", "解答する"),
        ("アンケートに", "かいとうする", "回答する"),
        ("新しい部屋で", "らんけーぶる", "LANケーブル"),
    ] {
        engine.clear_text();
        engine.forget_left();
        engine.set_context(left, "");
        let mut typed = Vec::new();
        for key in reading.chars() {
            typed = engine.append_text(&key.to_string()).suggestions;
        }
        assert_eq!(typed[0].text, expected, "{left}");
    }
}

/// 文節だけを打って選び直した表記は、同じ読みを打つとモデルの選ぶ表記より先に出る（ADR-053）。
#[test]
#[ignore = "ニューラル変換のモデルが要る"]
fn a_clause_just_chosen_comes_first() {
    let model = std::env::var("KUZUKEY_MODEL").expect("KUZUKEY_MODEL");
    let json = r#"{"zenzai":{"enable":true,"profile":"","backend":"cpu"},"learning":{"enable":true,"threshold":1}}"#;
    let mut engine = common::Home::new("zenzai-test-chosen", json).into_engine(&model);
    engine.load_config();
    for (reading, chosen) in [("しりょうを", "史料を"), ("ひょうじ", "標示")] {
        engine.clear_text();
        let suggestions = engine.append_text(reading).suggestions;
        assert_ne!(suggestions[0].text, chosen);
        let index = suggestions.iter().position(|s| s.text == chosen).unwrap();
        engine.commit_text(chosen, i32::try_from(index).unwrap());
        engine.clear_text();
        engine.forget_left();
        let mut typed = Vec::new();
        for key in reading.chars() {
            typed = engine.append_text(&key.to_string()).suggestions;
        }
        assert_eq!(typed[0].text, chosen);
    }
}

/// 辞書が片仮名を上に置く読みは、モデルが英字を選んでも片仮名を先頭にする。英字は次に残り、選べば次から
/// 先頭に出る。
#[test]
#[ignore = "ニューラル変換のモデルが要る"]
fn katakana_comes_before_the_same_word_in_english() {
    let model = std::env::var("KUZUKEY_MODEL").expect("KUZUKEY_MODEL");
    let json = r#"{"zenzai":{"enable":true,"profile":"","backend":"cpu"},"learning":{"enable":true,"threshold":1}}"#;
    let mut engine = common::Home::new("zenzai-test-katakana", json).into_engine(&model);
    engine.load_config();
    let typed = |engine: &mut common::TempEngine, keys: &str| {
        engine.clear_text();
        engine.forget_left();
        let mut typed = Vec::new();
        for key in keys.chars() {
            typed = engine.append_text(&key.to_string()).suggestions;
        }
        typed.into_iter().map(|s| s.text).collect::<Vec<_>>()
    };
    assert_eq!(typed(&mut engine, "bokkusu")[..2], ["ボックス", "BOX"]);
    for keep_shown in [0, 1] {
        typed(&mut engine, "bokkusu");
        assert_eq!(
            engine.edit_clauses(Action::Start, keep_shown).clauses[0].text,
            "ボックス"
        );
    }
    for (keys, expected) in [
        ("atarasiibokkusu", "新しいボックス"),
        ("siーemu", "CM"),
        ("siーdhiー", "CD"),
    ] {
        assert_eq!(typed(&mut engine, keys)[0], expected);
    }
    let index = typed(&mut engine, "bokkusu")
        .iter()
        .position(|text| text == "BOX")
        .unwrap();
    engine.commit_text("BOX", i32::try_from(index).unwrap());
    assert_eq!(typed(&mut engine, "bokkusu")[0], "BOX");
}

/// ローマ字の打ちかけが残る打鍵は、打ちかけを除いた読みが前に推論した打鍵の読みと同じなら、推論せず
/// （モデルを呼ばず）、前の打鍵の先頭の候補に打ちかけを足して見せる。読みが違う打鍵（「ん」「っ」が
/// 確定する打鍵など）は推論する（ADR-051）。
#[test]
#[ignore = "ニューラル変換のモデルが要る"]
fn skips_inference_while_romaji_is_pending() {
    let model = std::env::var("KUZUKEY_MODEL").expect("KUZUKEY_MODEL");
    let mut engine = engine(&model, true);
    let mut skipped_keys = 0;
    for keys in [
        "kyouhaiitenkidesune",
        "watasinonamaehanakamuradesu",
        "ittekimasu",
    ] {
        engine.clear_text();
        let mut inferred: Option<String> = None;
        let mut settled: Option<String> = None;
        for key in keys.chars() {
            let before = conversion_count();
            let composing = engine.append_text(&key.to_string());
            let inferences = conversion_count() - before;
            let hiragana = composing.hiragana.clone();
            let pending_count = hiragana
                .chars()
                .rev()
                .take_while(char::is_ascii_alphabetic)
                .count();
            let (base, pending) = hiragana.split_at(hiragana.len() - pending_count);
            if !pending.is_empty() && inferred.as_deref() == Some(base) {
                assert_eq!(inferences, 0, "{keys} {key}");
                skipped_keys += 1;
                if let Some(settled) = &settled {
                    let texts: Vec<&str> = composing
                        .suggestions
                        .iter()
                        .take(8)
                        .map(|s| s.text.as_str())
                        .collect();
                    assert!(
                        texts
                            .iter()
                            .any(|text| text.starts_with(settled.as_str())
                                && text.ends_with(pending)),
                        "{keys} {key}: {settled} + {pending} not in {texts:?}"
                    );
                }
            } else {
                // かなが 1 字も無い読みは、モデルに渡さない
                let has_kana = !base.is_empty();
                assert_eq!(inferences >= 1, has_kana, "{keys} {key}: {hiragana}");
                inferred = Some(hiragana.clone());
                settled = pending
                    .is_empty()
                    .then(|| composing.suggestions.first().map(|s| s.text.clone()))
                    .flatten();
            }
        }
    }
    assert!(skipped_keys >= 10, "{skipped_keys}");

    for (before_keys, key) in [("kyouhaiten", 'k'), ("kyouhaiit", 't')] {
        engine.clear_text();
        for typed in before_keys.chars() {
            engine.append_text(&typed.to_string());
        }
        let before = conversion_count();
        engine.append_text(&key.to_string());
        assert!(conversion_count() > before, "{before_keys}{key}");
    }
}

/// モデルが選んだ先頭の候補と合わない区切りの文も、候補に残る。
#[test]
#[ignore = "ニューラル変換のモデルが要る"]
fn keeps_sentences_the_model_did_not_choose() {
    let model = std::env::var("KUZUKEY_MODEL").expect("KUZUKEY_MODEL");
    let mut engine = engine(&model, true);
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
#[ignore = "ニューラル変換のモデルが要る"]
fn joins_katakana_clauses_that_make_one_word() {
    let model = std::env::var("KUZUKEY_MODEL").expect("KUZUKEY_MODEL");
    let mut engine = engine(&model, true);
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
#[ignore = "ニューラル変換のモデルが要る"]
fn keeps_a_dictionary_word_the_model_only_split() {
    let model = std::env::var("KUZUKEY_MODEL").expect("KUZUKEY_MODEL");
    for context in ["", "AAAAA", "AAAAA\r\n", "\r\n"] {
        let mut engine = engine(&model, true);
        engine.set_context(context, "");
        let (texts, _) = top(&mut engine, "keigu");
        assert_eq!(
            texts.first().map(String::as_str),
            Some("敬具"),
            "{context:?}"
        );
    }
}

/// 人名などや助詞まで含む 1 語で区切った、辞書の点数で大きく劣る表記を先頭にしない。
#[test]
#[ignore = "ニューラル変換のモデルが要る"]
fn an_unlikely_split_is_not_first() {
    let model = std::env::var("KUZUKEY_MODEL").expect("KUZUKEY_MODEL");
    let mut engine = engine(&model, true);
    for (keys, expected) in [
        ("igaiga", "以外が"),
        ("syoude", "章で"),
        ("soutenkennsite", "総点検して"),
    ] {
        engine.clear_text();
        let (texts, _) = top(&mut engine, keys);
        assert_eq!(texts.first().map(String::as_str), Some(expected));
    }
}

/// 番号の後の文でも、打っている途中で助詞の「に」を「2」にしない。数える語が付く数は残す。
#[test]
#[ignore = "ニューラル変換のモデルが要る"]
fn a_particle_after_a_number_in_the_context_stays_kana() {
    let model = std::env::var("KUZUKEY_MODEL").expect("KUZUKEY_MODEL");
    let mut engine = engine(&model, true);
    let mut failures = Vec::new();
    for (left, keys, expected) in [
        (
            "プリズム1から",
            "purizumunisetteisiteirunoni",
            "プリズムに設定しているのに",
        ),
        ("設定1から", "gamennnisetteisuru", "画面に設定する"),
        ("1回目から", "nikaimenosettei", "2回目の設定"),
    ] {
        engine.clear_text();
        engine.forget_left();
        engine.set_context(left, "");
        let mut last = String::new();
        for key in keys.chars() {
            last = engine.append_text(&key.to_string()).suggestions[0]
                .text
                .clone();
            if !expected.contains('2') && last.contains('2') {
                failures.push(format!("{left}|{keys}: {last}"));
            }
        }
        if last != expected {
            failures.push(format!("{left}|{keys}: {last} != {expected}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
