//! `Tests/KanaKanjiConverterModuleTests/ConverterAPI/UnicodeConversionTests.swift` の移植（1 件）。期待値は元のまま。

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
fn test_from_unicode() {
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("U+3042");
        let result = converter.unicode_candidates(&input);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "あ");
    }
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("U+1F607");
        let result = converter.unicode_candidates(&input);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "😇");
    }
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("u+3042");
        let result = converter.unicode_candidates(&input);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "あ");
    }
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("U3042");
        let result = converter.unicode_candidates(&input);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "あ");
    }
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("u3042");
        let result = converter.unicode_candidates(&input);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "あ");
    }
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("U+61");
        let result = converter.unicode_candidates(&input);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "a");
    }
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("U+189");
        let result = converter.unicode_candidates(&input);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "Ɖ");
    }
}
