//! `Tests/KanaKanjiConverterModuleTests/ConverterAPI/TimeExpressionTests.swift` の移植（1 件）。期待値は元のまま。

use kana_kanji_converter::converter_api::KanaKanjiConverter;
use kana_kanji_converter::input_management::{ComposingText, InputElement, InputStyle};
use swift_utils::characters;

fn make_direct_input(input: &str) -> ComposingText {
    let chars = characters(input);
    ComposingText::new(
        isize::try_from(chars.len()).unwrap_or(isize::MAX),
        chars
            .into_iter()
            .map(|c| InputElement::from_character(c, InputStyle::Direct))
            .collect(),
        input.to_owned(),
    )
}

#[test]
fn test_convert_to_time_expression() {
    let converter = KanaKanjiConverter::without_dictionary();

    let input1 = make_direct_input("123");
    let input2 = make_direct_input("1234");
    let input3 = make_direct_input("999");
    let input4 = make_direct_input("1260");
    let input5 = make_direct_input("2440");
    let input6 = make_direct_input("");
    let input7 = make_direct_input("あいうえ");
    let input8 = make_direct_input("13122");

    let candidates1 = converter.convert_to_time_expression(&input1);
    let candidates2 = converter.convert_to_time_expression(&input2);
    let candidates3 = converter.convert_to_time_expression(&input3);
    let candidates4 = converter.convert_to_time_expression(&input4);
    let candidates5 = converter.convert_to_time_expression(&input5);
    let candidates6 = converter.convert_to_time_expression(&input6);
    let candidates7 = converter.convert_to_time_expression(&input7);
    let candidates8 = converter.convert_to_time_expression(&input8);

    assert_eq!(candidates1.len(), 1);
    assert_eq!(candidates1.first().map(|c| c.text.as_str()), Some("1:23"));

    assert_eq!(candidates2.len(), 1);
    assert_eq!(candidates2.first().map(|c| c.text.as_str()), Some("12:34"));

    assert_eq!(candidates3.len(), 0);

    assert_eq!(candidates4.len(), 0);

    assert_eq!(candidates5.len(), 1);
    assert_eq!(candidates5.first().map(|c| c.text.as_str()), Some("24:40"));

    assert_eq!(candidates6.len(), 0);

    assert_eq!(candidates7.len(), 0);

    assert_eq!(candidates8.len(), 0);
}
