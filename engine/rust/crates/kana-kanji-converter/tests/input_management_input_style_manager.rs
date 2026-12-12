//! `Tests/KanaKanjiConverterModuleTests/InputManagement/InputStyleManagerTests.swift`
//!
//! Swift のテストは同じ一時ファイル名 `custom.tsv` を使い回す（XCTest は順に実行する）。
//! Rust のテストは並列に走るので、テストごとに別のファイル名にする。

use std::error::Error;
use std::path::PathBuf;

use kana_kanji_converter::input_management::{
    ComposingText, InputElement, InputPiece, InputStyle, InputStyleManager, InputTable,
    InputTableID, KeyElement, ValueElement,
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

fn temp_file(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("kuzukey_input_management_{name}"))
}

#[test]
fn test_custom_table_loading() -> TestResult {
    let url = temp_file("custom_loading.tsv");
    std::fs::write(&url, "a\tあ\nka\tか\n")?;
    let table = InputStyleManager::load_table(&url);
    std::fs::remove_file(&url)?;
    let table = table.map_err(|e| format!("{e:?}"))?;
    assert_eq!(table.applied(&[], &piece("a")), characters("あ"));
    assert_eq!(table.applied(&[ch("k")], &piece("a")), characters("か"));
    Ok(())
}

#[test]
fn test_custom_table_loading_with_blank_lines() -> TestResult {
    let url = temp_file("custom_blank_lines.tsv");
    std::fs::write(&url, "a\tあ\n\n\nka\tか\n")?;
    let table = InputStyleManager::load_table(&url);
    std::fs::remove_file(&url)?;
    let table = table.map_err(|e| format!("{e:?}"))?;
    assert_eq!(table.applied(&[], &piece("a")), characters("あ"));
    assert_eq!(table.applied(&[ch("k")], &piece("a")), characters("か"));
    Ok(())
}

#[test]
fn test_custom_table_loading_with_comment_lines() -> TestResult {
    let url = temp_file("custom_comment_lines.tsv");
    std::fs::write(&url, "a\tあ\n# here is comment\nka\tか\n")?;
    let table = InputStyleManager::load_table(&url);
    std::fs::remove_file(&url)?;
    let table = table.map_err(|e| format!("{e:?}"))?;
    assert_eq!(table.applied(&[], &piece("a")), characters("あ"));
    assert_eq!(table.applied(&[ch("k")], &piece("a")), characters("か"));
    Ok(())
}

#[test]
fn test_custom_table_loading_with_special_tokens() -> TestResult {
    let url = temp_file("custom_special.tsv");
    let lines = [
        "n{any character}\tん{any character}",
        "n{composition-separator}\tん",
        "{lbracket}{rbracket}\t{}",
    ]
    .join("\n");
    std::fs::write(&url, lines)?;
    let table = InputStyleManager::load_table(&url);
    std::fs::remove_file(&url)?;
    let table = table.map_err(|e| format!("{e:?}"))?;
    // n<any> -> ん<any>
    assert_eq!(table.applied(&[ch("n")], &piece("a")), characters("んa"));
    // n followed by end-of-text -> ん
    assert_eq!(
        table.applied(&[ch("n")], &InputPiece::CompositionSeparator),
        characters("ん")
    );
    // "{" then "}" -> "{}"
    assert_eq!(table.applied(&[ch("{")], &piece("}")), characters("{}"));
    Ok(())
}

#[test]
fn test_table_registeration() -> TestResult {
    InputStyleManager::register_input_style(
        InputTable::from_pairs([(
            vec![KeyElement::Piece(piece("k")), KeyElement::Piece(piece("a"))],
            vec![ValueElement::Character(ch("か"))],
        )])?,
        "か",
    );
    let style = InputStyle::Mapped(InputTableID::TableName("か".to_owned()));
    let mut c = ComposingText::default();
    c.insert_at_cursor_position(vec![InputElement::from_character(ch("k"), style.clone())]);
    c.insert_at_cursor_position(vec![InputElement::from_character(ch("a"), style)]);
    assert_eq!(c.convert_target(), "か");
    Ok(())
}
