//! 校正支援を、実際の辞書で通す（語の区切りと品詞 ID は辞書で決まるため）。

use std::sync::atomic::{AtomicUsize, Ordering};

use kuzukey_server::engine::Engine;
use shared::proto::edit_clauses_request::Action;
use shared::proto::Suggestion;

mod common;

fn engine(enable: bool) -> Engine {
    // テストは並列に走るので、設定ファイルは呼び出しごとに分ける
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let settings = std::env::temp_dir().join(format!(
        "kuzukey-proofread-test-{}-{}.json",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let json = format!(
        r#"{{"zenzai":{{"enable":false}},"learning":{{"enable":false}},"input":{{"proofreading":{enable}}}}}"#
    );
    std::fs::write(&settings, json).unwrap();
    let engine = Engine::new(common::paths("", Some(settings.clone()))).unwrap();
    std::fs::remove_file(settings).unwrap();
    engine
}

fn typed(engine: &mut Engine, romaji: &str) -> Vec<Suggestion> {
    engine.clear_text();
    let mut suggestions = Vec::new();
    for index in 0..romaji.len() {
        suggestions = engine.append_text(&romaji[index..index + 1]).suggestions;
    }
    suggestions
}

/// (先頭の候補, 2 番目の候補, 2 番目の候補の印)
fn top(engine: &mut Engine, romaji: &str) -> (String, String, String) {
    let suggestions = typed(engine, romaji);
    let second = suggestions.get(1).cloned().unwrap_or_default();
    (
        suggestions.first().cloned().unwrap_or_default().text,
        second.text,
        second.note,
    )
}

#[test]
fn adds_the_fixed_candidate_second() {
    let mut engine = engine(true);
    for (romaji, first, second, note) in [
        ("mireru", "見れる", "見られる", "ら抜きの訂正"),
        ("taberenai", "食べれない", "食べられない", "ら抜きの訂正"),
        ("korenai", "来れない", "来られない", "ら抜きの訂正"),
        ("okirenai", "起きれない", "起きられない", "ら抜きの訂正"),
        ("yomasasete", "読まさせて", "読ませて", "さ入れの訂正"),
        ("asobasasete", "遊ばさせて", "遊ばせて", "さ入れの訂正"),
        ("iwasasete", "言わさせて", "言わせて", "さ入れの訂正"),
        ("nomasasete", "飲まさせて", "飲ませて", "さ入れの訂正"),
        ("tukurasasete", "作らさせて", "作らせて", "さ入れの訂正"),
        ("kaerasasete", "帰らさせて", "帰らせて", "さ入れの訂正"),
        ("wasurerenai", "忘れれない", "忘れられない", "ら抜きの訂正"),
        (
            "eigawomirete",
            "映画を見れて",
            "映画を見られて",
            "ら抜きの訂正",
        ),
        (
            "yasumasaseteitadakimasu",
            "休まさせていただきます",
            "休ませていただきます",
            "さ入れの訂正",
        ),
        (
            "ossyarareta",
            "おっしゃられた",
            "おっしゃった",
            "二重敬語の訂正",
        ),
        (
            "oyomininarareru",
            "お読みになられる",
            "お読みになる",
            "二重敬語の訂正",
        ),
        (
            "ossyararetai",
            "おっしゃられたい",
            "おっしゃりたい",
            "二重敬語の訂正",
        ),
        (
            "gorannninarareta",
            "ご覧になられた",
            "ご覧になった",
            "二重敬語の訂正",
        ),
        (
            "goriyouninarareru",
            "ご利用になられる",
            "ご利用になる",
            "二重敬語の訂正",
        ),
        ("akereru", "開けれる", "開けられる", "ら抜きの訂正"),
    ] {
        assert_eq!(
            top(&mut engine, romaji),
            (first.to_string(), second.to_string(), note.to_string()),
            "{romaji}"
        );
    }
}

#[test]
fn leaves_correct_input_alone() {
    let mut on = engine(true);
    let mut off = engine(false);
    for romaji in [
        "kireru",
        "kaereru",
        "ureru",
        "wasureru",
        "mirareru",
        "taberareru",
        "nanikasasete",
        "tabesasete",
        "hanasasete",
        "ikasasete",
        "wakasasete",
        "ugokasasete",
        "warubireru",
        "arawareru",
        "mamireru",
        "nagareninoreru",
        "osewaninarareru",
        "kakereru",
        "mireba",
        "ogenkininarareta",
        "yomasete",
        "funniki",
        "kyouhaiitenkidesune",
        "watasinonamaehanakamuradesu",
        "syachouninarareru",
        "yomerebaii",
        "kakereru",
        "todokerenai",
    ] {
        let expected = typed(&mut off, romaji);
        assert!(expected.iter().all(|s| s.note.is_empty()), "{romaji}");
        assert_eq!(typed(&mut on, romaji), expected, "{romaji}");
    }
    // 切っているときは、誤りがあっても足さない
    assert!(typed(&mut off, "mireru").iter().all(|s| s.note.is_empty()));
}

#[test]
fn committing_the_fixed_candidate_keeps_the_rest_of_the_input() {
    let mut engine = engine(true);
    let suggestions = typed(&mut engine, "mireru");
    let fixed = &suggestions[1];
    assert_eq!(fixed.text, "見られる");
    let rest = engine.shrink_text(fixed.corresponding_count, &fixed.text, 1);
    assert_eq!(rest.hiragana, "");
}

#[test]
fn clause_candidates_show_the_fix_second() {
    let mut engine = engine(true);
    typed(&mut engine, "mireru");
    let response = engine.edit_clauses(Action::Start, 0);
    assert_eq!(response.candidates[0], "見れる");
    assert_eq!(response.candidates[1], "見られる");
    assert_eq!(response.notes[1], "ら抜きの訂正");
    assert!(response.notes[0].is_empty());
    assert_eq!(response.selection, 0);
}
