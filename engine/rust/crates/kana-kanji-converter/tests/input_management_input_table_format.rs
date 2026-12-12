//! `Tests/KanaKanjiConverterModuleTests/InputManagement/InputTableFormatTests.swift`

use kana_kanji_converter::input_management::InputStyleManager;
use kana_kanji_converter::input_management::input_style_manager::{
    FormatError, FormatErrorCase, FormatReport, Side,
};

fn invalid_lines(content: &str) -> Result<Vec<FormatError>, String> {
    match InputStyleManager::check_format(content) {
        FormatReport::InvalidLines(errs) => Ok(errs),
        FormatReport::FullyValid => Err("Expected invalidLines".to_owned()),
    }
}

fn err(line: usize, error: FormatErrorCase) -> FormatError {
    FormatError { line, error }
}

#[test]
fn test_fully_valid() {
    let content = [
        "a\tあ",
        "k{shift 0}\tか",
        "n{any character}\tん{any character}",
        "{lbracket}{rbracket}\t[]",
    ]
    .join("\n");
    let rep = InputStyleManager::check_format(&content);
    if let FormatReport::InvalidLines(errs) = rep {
        panic_unexpected(&errs);
    }
}

#[expect(
    clippy::panic,
    reason = "Swift の XCTFail(\"Unexpected errors: ...\") に当たる"
)]
fn panic_unexpected(errs: &[FormatError]) {
    panic!("Unexpected errors: {errs:?}");
}

#[test]
fn test_invalid_tab_count() -> Result<(), String> {
    let content = "a\t\tあ"; // tabが2個
    let errs = invalid_lines(content)?;
    assert!(errs.contains(&err(0, FormatErrorCase::InvalidTabCount { found: 2 })));
    Ok(())
}

#[test]
fn test_unknown_brace_token_key() -> Result<(), String> {
    let content = "{unknown}\tあ";
    let errs = invalid_lines(content)?;
    assert!(errs.contains(&err(
        0,
        FormatErrorCase::UnknownBraceToken {
            token: "unknown".to_owned(),
            side: Side::Key
        }
    )));
    Ok(())
}

#[test]
fn test_unknown_brace_token_value() -> Result<(), String> {
    let content = "a\t{unknown}";
    let errs = invalid_lines(content)?;
    assert!(errs.contains(&err(
        0,
        FormatErrorCase::UnknownBraceToken {
            token: "unknown".to_owned(),
            side: Side::Value
        }
    )));
    Ok(())
}

#[test]
fn test_unclosed_brace() -> Result<(), String> {
    let content = "{shift 0\tか"; // 未閉鎖
    let errs = invalid_lines(content)?;
    assert!(errs.contains(&err(0, FormatErrorCase::UnclosedBrace)));
    Ok(())
}

#[test]
fn test_shift_not_at_tail() -> Result<(), String> {
    let content = "a{shift 0}b\tX";
    let errs = invalid_lines(content)?;
    assert!(errs.contains(&err(
        0,
        FormatErrorCase::ShiftTokenNotAtTail {
            token: "shift 0".to_owned()
        }
    )));
    Ok(())
}

#[test]
fn test_line_number_with_former_comment() -> Result<(), String> {
    let content = "#comment\na{shift 0}b\tX";
    let errs = invalid_lines(content)?;
    assert!(errs.contains(&err(0, FormatErrorCase::InvalidTabCount { found: 0 })));
    assert!(errs.contains(&err(
        1,
        FormatErrorCase::ShiftTokenNotAtTail {
            token: "shift 0".to_owned()
        }
    )));
    Ok(())
}

#[test]
fn test_duplicate_different_value() -> Result<(), String> {
    let content = ["ka\tか", "ka\tカ"].join("\n");
    let errs = invalid_lines(&content)?;
    assert_eq!(errs.len(), 1);
    assert_eq!(
        Some(&err(
            1,
            FormatErrorCase::DuplicateRule {
                first_defined_at: 0
            }
        )),
        errs.first()
    );
    Ok(())
}

#[test]
fn test_duplicate_same_value() -> Result<(), String> {
    let content = ["ka\tか", "ka\tか"].join("\n");
    let errs = invalid_lines(&content)?;
    assert_eq!(errs.len(), 1);
    assert_eq!(
        Some(&err(
            1,
            FormatErrorCase::DuplicateRule {
                first_defined_at: 0
            }
        )),
        errs.first()
    );
    Ok(())
}
