//! `Tests/KanaKanjiConverterModuleTests/InputManagement/InputTablesTests.swift`（クラス `Roman2KanaTests`）
//!
//! 期待値は元のまま。Swift の `Dictionary` リテラルは、書いた順のペアの列で渡す。

use std::collections::BTreeSet;
use std::error::Error;

use kana_kanji_converter::input_management::{
    InputPiece, InputStyleManager, InputTable, InputTableID, KeyElement, Modifier, ValueElement,
    input_table::Ordering,
};
use swift_utils::{Character, characters};

type TestResult = Result<(), Box<dyn Error>>;

#[expect(
    clippy::expect_used,
    reason = "テストのリテラルは必ず 1 文字（Swift の Character(\"x\") と同じ）"
)]
fn ch(s: &str) -> Character {
    Character::new(s).expect("single grapheme literal")
}

fn piece(s: &str) -> InputPiece {
    InputPiece::Character(ch(s))
}

fn kp(s: &str) -> KeyElement {
    KeyElement::Piece(piece(s))
}

fn vc(s: &str) -> ValueElement {
    ValueElement::Character(ch(s))
}

fn key(intention: &str, input: &str, modifiers: &[Modifier]) -> InputPiece {
    InputPiece::Key {
        intention: Some(ch(intention)),
        input: ch(input),
        modifiers: modifiers.iter().copied().collect::<BTreeSet<_>>(),
    }
}

#[test]
fn test_to_hiragana() {
    let table = InputStyleManager::shared().table(&InputTableID::DefaultRomanToKana);
    // xtsu -> っ
    assert_eq!(table.applied(&characters(""), &piece("x")), characters("x"));
    assert_eq!(
        table.applied(&characters("x"), &piece("t")),
        characters("xt")
    );
    assert_eq!(
        table.applied(&characters("xt"), &piece("s")),
        characters("xts")
    );
    assert_eq!(
        table.applied(&characters("xts"), &piece("u")),
        characters("っ")
    );

    // kanto -> かんと
    assert_eq!(table.applied(&characters(""), &piece("k")), characters("k"));
    assert_eq!(
        table.applied(&characters("k"), &piece("a")),
        characters("か")
    );
    assert_eq!(
        table.applied(&characters("か"), &piece("n")),
        characters("かn")
    );
    assert_eq!(
        table.applied(&characters("かn"), &piece("t")),
        characters("かんt")
    );
    assert_eq!(
        table.applied(&characters("かんt"), &piece("o")),
        characters("かんと")
    );

    // zl -> →
    assert_eq!(table.applied(&characters(""), &piece("z")), characters("z"));
    assert_eq!(
        table.applied(&characters("z"), &piece("l")),
        characters("→")
    );

    // TT -> TT
    assert_eq!(
        table.applied(&characters("T"), &piece("T")),
        characters("TT")
    );

    // n<any> -> ん<any>
    assert_eq!(
        table.applied(&characters("n"), &piece("。")),
        characters("ん。")
    );
    assert_eq!(
        table.applied(&characters("n"), &piece("+")),
        characters("ん+")
    );
    assert_eq!(
        table.applied(&characters("n"), &piece("N")),
        characters("んN")
    );
    assert_eq!(
        table.applied(&characters("n"), &InputPiece::CompositionSeparator),
        characters("ん")
    );

    // nyu
    assert_eq!(
        table.applied(&characters("ny"), &piece("u")),
        characters("にゅ")
    );
}

#[test]
fn test_any1_cases() -> TestResult {
    let table = InputTable::from_pairs([
        (vec![KeyElement::Any1, KeyElement::Any1], vec![vc("😄")]),
        (vec![kp("s"), kp("s")], vec![vc("ß")]),
        (vec![kp("a"), kp("z"), kp("z")], vec![vc("Q")]),
        (
            vec![KeyElement::Any1, KeyElement::Any1, KeyElement::Any1],
            vec![vc("["), ValueElement::Any1, vc("]")],
        ),
        (
            vec![kp("n"), KeyElement::Any1],
            vec![vc("ん"), ValueElement::Any1],
        ),
    ])?;
    assert_eq!(
        table.applied(&characters("a"), &piece("b")),
        characters("ab")
    );
    assert_eq!(
        table.applied(&characters("abc"), &piece("d")),
        characters("abcd")
    );
    assert_eq!(table.applied(&characters(""), &piece("z")), characters("z"));
    assert_eq!(
        table.applied(&characters("z"), &piece("z")),
        characters("😄")
    );
    assert_eq!(
        table.applied(&characters("z"), &piece("s")),
        characters("zs")
    );
    assert_eq!(
        table.applied(&characters("s"), &piece("s")),
        characters("ß")
    );
    assert_eq!(
        table.applied(&characters("az"), &piece("z")),
        characters("Q")
    );
    assert_eq!(
        table.applied(&characters("ss"), &piece("s")),
        characters("[s]")
    );
    assert_eq!(
        table.applied(&characters("sr"), &piece("s")),
        characters("srs")
    );
    assert_eq!(
        table.applied(&characters("n"), &piece("t")),
        characters("んt")
    );
    assert_eq!(
        table.applied(&characters("n"), &piece("n")),
        characters("んn")
    );
    Ok(())
}

#[test]
fn test_kana_jis() {
    let table = InputStyleManager::shared().table(&InputTableID::DefaultKanaJIS);
    assert_eq!(
        table.applied(&characters(""), &piece("q")),
        characters("た")
    );
    assert_eq!(
        table.applied(&characters("た"), &piece("＠")),
        characters("だ")
    );
    assert_eq!(
        table.applied(&characters(""), &key("0", "0", &[Modifier::Shift])),
        characters("を")
    );
    assert_eq!(
        table.applied(&characters("た"), &key("＠", "@", &[])),
        characters("だ")
    );
    assert_eq!(
        table.applied(&characters(""), &key("0", "0", &[Modifier::Shift])),
        characters("を")
    );
    assert_eq!(
        table.applied(&characters(""), &piece("Q")),
        characters("た")
    );
    assert_eq!(
        table.applied(&characters(""), &piece("！")),
        characters("ぬ")
    );
    assert_eq!(
        table.applied(&characters(""), &piece("”")),
        characters("ふ")
    );
    assert_eq!(
        table.applied(&characters(""), &piece("〜")),
        characters("へ")
    );
    assert_eq!(
        table.applied(&characters(""), &piece("＊")),
        characters("け")
    );
    assert_eq!(
        table.applied(&characters(""), &piece("＋")),
        characters("れ")
    );
    assert_eq!(
        table.applied(&characters(""), &piece("＝")),
        characters("ほ")
    );
    assert_eq!(
        table.applied(&characters(""), &piece("｀")),
        characters("゛")
    );
    assert_eq!(
        table.applied(&characters(""), &piece("｜")),
        characters("ー")
    );
}

#[test]
fn test_kana_us() {
    let table = InputStyleManager::shared().table(&InputTableID::DefaultKanaUS);
    assert_eq!(
        table.applied(&characters(""), &piece("t")),
        characters("か")
    );
    assert_eq!(
        table.applied(&characters(""), &piece("T")),
        characters("か")
    );
}

#[test]
fn test_desktop_roman_to_kana() {
    let table = InputStyleManager::shared().table(&InputTableID::DefaultRomanToKana);
    assert_eq!(
        table.applied(&characters("k"), &piece("a")),
        characters("か")
    );
    assert_eq!(
        table.applied(&characters(""), &key("「", "[", &[])),
        characters("「")
    );
    assert_eq!(
        table.applied(&characters("ん"), &key("「", "[", &[])),
        characters("ん「")
    );
    assert_eq!(
        table.applied(&characters("ん"), &key("『", "{", &[])),
        characters("ん『")
    );
}

#[test]
fn test_azik_compatibility() {
    let table = InputStyleManager::shared().table(&InputTableID::DefaultAZIK);
    let mappings: [(&str, &str); 10] = [
        ("ji", "じ"),
        ("jk", "じん"),
        ("ci", "ち"),
        ("ck", "ちん"),
        ("jya", "じゃ"),
        ("lka", "ヵ"),
        ("lke", "ヶ"),
        ("lwa", "ゎ"),
        ("tgu", "とぅ"),
        ("km", "かも"),
    ];
    for (stroke, expected) in mappings {
        let mut text: Vec<Character> = Vec::new();
        for character in characters(stroke) {
            text = table.applied(&text, &InputPiece::Character(character));
        }
        let joined: String = text.iter().map(Character::as_str).collect();
        assert_eq!(joined, expected, "{stroke}");
    }
}

#[test]
fn test_table_merge() -> TestResult {
    let table1 = InputTable::from_pairs([
        (vec![kp("k"), kp("a")], vec![vc("か")]),
        (vec![kp("s"), kp("a")], vec![vc("さ")]),
        (vec![kp("t"), kp("a")], vec![vc("た")]),
    ])?;
    let table2 = InputTable::from_pairs([
        (vec![kp("s"), kp("a")], vec![vc("し")]),
        (vec![kp("t"), kp("a")], vec![vc("ち")]),
    ])?;
    let table3 = InputTable::from_pairs([(vec![kp("t"), kp("a")], vec![vc("つ")])])?;
    let table = InputTable::from_tables(&[table1, table2, table3], Ordering::LastInputWins);
    assert_eq!(
        table.applied(&characters("k"), &piece("a")),
        characters("か")
    );
    assert_eq!(
        table.applied(&characters("s"), &piece("a")),
        characters("し")
    );
    assert_eq!(
        table.applied(&characters("t"), &piece("a")),
        characters("つ")
    );
    Ok(())
}
