//! `Tests/KanaKanjiConverterModuleTests/InputManagement/InputTableExportTests.swift`
//!
//! 期待値は元のまま。Swift の `Dictionary` リテラルは、書いた順のペアの列で渡す。

use std::collections::{BTreeSet, HashSet};
use std::error::Error;

use kana_kanji_converter::input_management::input_style_manager::ExportError;
use kana_kanji_converter::input_management::input_tables::default_roman_to_kana_map;
use kana_kanji_converter::input_management::{
    InputPiece, InputStyleManager, InputTable, KeyElement, Modifier, ValueElement,
};
use swift_utils::Character;

type TestResult = Result<(), Box<dyn Error>>;

#[expect(
    clippy::expect_used,
    reason = "テストのリテラルは必ず 1 文字（Swift の Character(\"x\") と同じ）"
)]
fn ch(s: &str) -> Character {
    Character::new(s).expect("single grapheme literal")
}

fn kp(s: &str) -> KeyElement {
    KeyElement::Piece(InputPiece::Character(ch(s)))
}

fn vc(s: &str) -> ValueElement {
    ValueElement::Character(ch(s))
}

fn kk(intention: &str, input: &str) -> KeyElement {
    KeyElement::Piece(InputPiece::Key {
        intention: Some(ch(intention)),
        input: ch(input),
        modifiers: BTreeSet::from([Modifier::Shift]),
    })
}

fn line_set(tsv: &str) -> HashSet<&str> {
    tsv.split('\n').collect()
}

#[test]
fn test_export_table_encodes_characters_and_tokens() -> TestResult {
    // Build a table with: "ka" -> "か",
    // "n" + any1 -> "ん" + any1,
    // "n" + composition-separator -> "ん",
    // "{" "}" -> "{" "}"
    let table = InputTable::from_pairs([
        (vec![kp("k"), kp("a")], vec![vc("か")]),
        (
            vec![kp("n"), KeyElement::Any1],
            vec![vc("ん"), ValueElement::Any1],
        ),
        (
            vec![kp("n"), KeyElement::Piece(InputPiece::CompositionSeparator)],
            vec![vc("ん")],
        ),
        (vec![kp("{"), kp("}")], vec![vc("{"), vc("}")]),
    ])?;

    let tsv = InputStyleManager::export_table(&table).map_err(|e| format!("{e:?}"))?;
    let lines = line_set(&tsv);

    // Expect braces to be tokenized, and any1/composition-separator encoded.
    let expected: HashSet<&str> = [
        "ka\tか",
        "n{any character}\tん{any character}",
        "n{composition-separator}\tん",
        "{lbracket}{rbracket}\t{lbracket}{rbracket}",
    ]
    .into_iter()
    .collect();

    assert_eq!(lines, expected);
    Ok(())
}

#[test]
fn test_export_table_encodes_shift_keys() -> TestResult {
    // key: "k" then Shift+0 → value: "X"
    // key: Shift+_ → value: "Y"
    let table = InputTable::from_pairs([
        (vec![kp("k"), kk("0", "0")], vec![vc("X")]),
        (vec![kk("_", "_")], vec![vc("Y")]),
    ])?;

    let tsv = InputStyleManager::export_table(&table).map_err(|e| format!("{e:?}"))?;
    let lines = line_set(&tsv);

    let expected: HashSet<&str> = ["k{shift 0}\tX", "{shift _}\tY"].into_iter().collect();
    assert_eq!(lines, expected);
    Ok(())
}

#[test]
fn test_export_table_throws_on_unsupported_key() -> TestResult {
    // Unsupported key: Shift+A (only Shift+0 and Shift+_ are supported)
    let table = InputTable::from_pairs([(vec![kk("A", "A")], vec![vc("Z")])])?;

    // Verify the error type is ExportError.unsupportedKeyElement
    let result = InputStyleManager::export_table(&table);
    assert!(matches!(result, Err(ExportError::UnsupportedKeyElement(_))));
    Ok(())
}

#[test]
fn test_keeping_original_order() -> TestResult {
    let url = std::env::temp_dir().join(format!(
        "kuzukey_input_management_{}_export_order.tsv",
        std::process::id()
    ));
    std::fs::write(&url, "a\tあ\nka\tか\n")?;
    let table = InputStyleManager::load_table(&url);
    std::fs::remove_file(&url)?;
    let table = table.map_err(|e| format!("{e:?}"))?;
    let tsv = InputStyleManager::export_table(&table).map_err(|e| format!("{e:?}"))?;
    let expected = "a\tあ\nka\tか";
    assert_eq!(tsv, expected);
    Ok(())
}

#[test]
fn test_default_table_export() -> TestResult {
    let table = InputTable::default_roman_to_kana();
    let tsv = InputStyleManager::export_table(&table).map_err(|e| format!("{e:?}"))?;
    // 表の順（元の対の順）のあとに、末尾の規則が 3 つ続く
    let mut expected: Vec<String> = default_roman_to_kana_map()
        .iter()
        .map(|(key, value)| format!("{key}\t{value}"))
        .collect();
    expected.extend(
        [
            "{composition-separator}\t",
            "n{composition-separator}\tん",
            "n{any character}\tん{any character}",
        ]
        .map(str::to_owned),
    );
    assert_eq!(tsv, expected.join("\n"));
    Ok(())
}
