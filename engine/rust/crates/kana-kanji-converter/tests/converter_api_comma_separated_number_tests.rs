//! `Tests/KanaKanjiConverterModuleTests/ConverterAPI/CommaSeparatedNumberTests.swift` の移植（1 件）。期待値は元のまま。

use kana_kanji_converter::converter_api::{Candidate, KanaKanjiConverter};
use kana_kanji_converter::input_management::{ComposingText, InputElement, InputStyle};
use swift_utils::characters;

fn make_direct_input(input: &str) -> ComposingText {
    let chars = characters(input);
    ComposingText::new(
        i64::try_from(chars.len()).map_or(0, |n| n as isize),
        chars
            .into_iter()
            .map(|c| InputElement::from_character(c, InputStyle::Direct))
            .collect(),
        input.to_owned(),
    )
}

#[test]
fn test_comma_separated_number_candidates() {
    let converter = KanaKanjiConverter::without_dictionary();

    let result = |text: &str| -> Vec<Candidate> {
        converter.comma_separated_number_candidates(&make_direct_input(text))
    };

    let r1 = result("49000");
    assert_eq!(r1.first().map(|c| c.text.as_str()), Some("49,000"));

    let r2 = result("109428081");
    assert_eq!(r2.first().map(|c| c.text.as_str()), Some("109,428,081"));

    let r3 = result("2129.49");
    assert_eq!(r3.first().map(|c| c.text.as_str()), Some("2,129.49"));

    let r4 = result("-13932");
    assert_eq!(r4.first().map(|c| c.text.as_str()), Some("-13,932"));

    let r5 = result("12");
    assert!(r5.is_empty());

    let r6 = result("1A9B");
    assert!(r6.is_empty());

    let r7 = result("１２３");
    assert!(r7.is_empty());
}
