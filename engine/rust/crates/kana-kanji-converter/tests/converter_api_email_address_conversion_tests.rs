//! `Tests/KanaKanjiConverterModuleTests/ConverterAPI/EmailAddressConversionTests.swift` の移植（1 件）。期待値は元のまま。

use kana_kanji_converter::converter_api::KanaKanjiConverter;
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

fn contains(result: &[kana_kanji_converter::converter_api::Candidate], text: &str) -> bool {
    result.iter().any(|c| c.text == text)
}

#[test]
fn testto_email_address_candidates() {
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("azooKey@");
        let result = converter.to_email_address_candidates(&input);
        assert!(!result.is_empty());
        assert!(contains(&result, "azooKey@gmail.com"));
        assert!(contains(&result, "azooKey@icloud.com"));
        assert!(contains(&result, "azooKey@yahoo.co.jp"));
        assert!(contains(&result, "azooKey@i.softbank.jp"));
    }

    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("my.dev_az@");
        let result = converter.to_email_address_candidates(&input);
        assert!(!result.is_empty());
        assert!(contains(&result, "my.dev_az@gmail.com"));
        assert!(contains(&result, "my.dev_az@icloud.com"));
        assert!(contains(&result, "my.dev_az@yahoo.co.jp"));
        assert!(contains(&result, "my.dev_az@i.softbank.jp"));
    }

    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("@");
        let result = converter.to_email_address_candidates(&input);
        assert!(!result.is_empty());
        assert!(contains(&result, "@gmail.com"));
        assert!(contains(&result, "@icloud.com"));
        assert!(contains(&result, "@yahoo.co.jp"));
        assert!(contains(&result, "@i.softbank.jp"));
    }

    // New tests for partial domain inputs
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("azooKey@g");
        let result = converter.to_email_address_candidates(&input);
        assert!(!result.is_empty());
        assert!(contains(&result, "azooKey@gmail.com"));
        assert!(contains(&result, "azooKey@googlemail.com"));
        assert!(!contains(&result, "azooKey@yahoo.co.jp"));
    }

    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("azooKey@y");
        let result = converter.to_email_address_candidates(&input);
        assert!(!result.is_empty());
        assert!(contains(&result, "azooKey@yahoo.co.jp"));
        assert!(contains(&result, "azooKey@yahoo.ne.jp"));
        assert!(contains(&result, "azooKey@ybb.ne.jp"));
        assert!(contains(&result, "azooKey@ymobile.ne.jp"));
        assert!(!contains(&result, "azooKey@gmail.com"));
    }
}
