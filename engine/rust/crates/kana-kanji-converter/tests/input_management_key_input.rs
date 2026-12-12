//! `Tests/KanaKanjiConverterModuleTests/InputManagement/KeyInputTests.swift`
//!
//! 期待値は元のまま。Swift の `Dictionary` リテラルは、書いた順のペアの列で渡す。

use std::collections::BTreeSet;
use std::error::Error;

use kana_kanji_converter::input_management::{
    ComposingText, InputElement, InputPiece, InputStyle, InputStyleManager, InputTable,
    InputTableID, KeyElement, Modifier, ValueElement,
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

fn shift_key(intention: &str, input: &str) -> InputPiece {
    InputPiece::Key {
        intention: Some(ch(intention)),
        input: ch(input),
        modifiers: BTreeSet::from([Modifier::Shift]),
    }
}

fn kk(intention: &str, input: &str) -> KeyElement {
    KeyElement::Piece(shift_key(intention, input))
}

#[test]
fn test_key_specific_rule_beats_character_rule() -> TestResult {
    let table = InputTable::from_pairs([
        (vec![kk("0", "0")], vec![vc("あ")]),
        (vec![kp("0")], vec![vc("い")]),
    ])?;

    assert_eq!(
        table.applied(&characters(""), &shift_key("0", "0")),
        characters("あ")
    );
    assert_eq!(
        table.applied(&characters(""), &piece("0")),
        characters("い")
    );
    Ok(())
}

#[test]
fn test_key_rule_only() -> TestResult {
    // {shift 0} のみがある場合、.key は一致、.character は素通り
    let path = std::env::temp_dir().join("kuzukey_input_management_custom_key_only.tsv");
    std::fs::write(&path, "{shift 0}\tA")?;
    std::fs::remove_file(&path)?;

    let table = InputTable::from_pairs([(vec![kk("0", "0")], vec![vc("A")])])?;

    assert_eq!(
        table.applied(&characters(""), &shift_key("0", "0")),
        characters("A")
    );
    assert_eq!(table.applied(&characters(""), &piece("0")), characters("0"));
    Ok(())
}

#[test]
fn test_character_rule_only() -> TestResult {
    // 0 のみがある場合、.key も .character も一致
    let table = InputTable::from_pairs([(vec![kp("0")], vec![vc("Z")])])?;
    assert_eq!(
        table.applied(&characters(""), &shift_key("0", "0")),
        characters("Z")
    );
    assert_eq!(table.applied(&characters(""), &piece("0")), characters("Z"));
    Ok(())
}

#[test]
fn test_shift_underscore_priority() -> TestResult {
    // {shift _} と _ の両方がある場合の優先
    let table = InputTable::from_pairs([
        (vec![kk("_", "_")], vec![vc("X")]),
        (vec![kp("_")], vec![vc("Y")]),
    ])?;
    assert_eq!(
        table.applied(&characters(""), &shift_key("_", "_")),
        characters("X")
    );
    assert_eq!(table.applied(&characters(""), &piece("_")), characters("Y"));
    Ok(())
}

#[test]
fn test_any_character_captures_key_intention() -> TestResult {
    // {any character} は .key(intention: c) にも一致し、c を代入できる
    let table = InputTable::from_pairs([(
        vec![kp("n"), KeyElement::Any1],
        vec![vc("ん"), ValueElement::Any1],
    )])?;
    assert_eq!(
        table.applied(&characters("n"), &shift_key("a", "a")),
        characters("んa")
    );
    Ok(())
}

#[test]
fn test_key_at_tail_matches() -> TestResult {
    let table = InputTable::from_pairs([(vec![kp("k"), kk("0", "0")], vec![vc("か")])])?;

    // buffer に 'k' があり、追加入力が .key(intention: "0", [.shift]) の場合に一致
    assert_eq!(
        table.applied(&characters("k"), &shift_key("0", "0")),
        characters("か")
    );

    // 単なる文字 '0' では一致せず、素通り
    assert_eq!(
        table.applied(&characters("k"), &piece("0")),
        characters("k0")
    );
    Ok(())
}

#[test]
fn test_key_at_tail_priority_over_character() -> TestResult {
    // k{shift 0} と k0 の両方があり、.key を優先
    let table = InputTable::from_pairs([
        (vec![kp("k"), kk("0", "0")], vec![vc("か")]),
        (vec![kp("k"), kp("0")], vec![vc("こ")]),
    ])?;

    // .key は k{shift 0} に一致
    assert_eq!(
        table.applied(&characters("k"), &shift_key("0", "0")),
        characters("か")
    );
    // 文字 '0' は k0 に一致
    assert_eq!(
        table.applied(&characters("k"), &piece("0")),
        characters("こ")
    );
    Ok(())
}

#[test]
fn test_composing_text_with_key() -> TestResult {
    // ComposingText 上でも .key 入力が適用されること
    let table = InputTable::from_pairs([
        (vec![kk("0", "0")], vec![vc("が")]),
        (vec![kp("0")], vec![vc("お")]),
    ])?;
    let name = "0-or-shift-0-285913";
    InputStyleManager::register_input_style(table, name);
    let style = InputStyle::Mapped(InputTableID::TableName(name.to_owned()));
    let mut c = ComposingText::default();
    // カスタムテーブルに対して .key を1要素入力
    c.insert_at_cursor_position(vec![InputElement::new(shift_key("0", "0"), style.clone())]);
    assert_eq!(c.convert_target(), "が");

    // 文字としての "0" は文字変換側に一致
    c.insert_str_at_cursor_position("0", &style);
    assert_eq!(c.convert_target(), "がお");
    Ok(())
}
