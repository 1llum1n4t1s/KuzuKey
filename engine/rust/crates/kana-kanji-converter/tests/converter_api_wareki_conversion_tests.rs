//! `Tests/KanaKanjiConverterModuleTests/ConverterAPI/WarekiConversionTests.swift` の移植（2 件）。期待値は元のまま。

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
fn test_seireki2_wareki() {
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("2019ねん");
        let result = converter.to_wareki_candidates(&input);
        assert_eq!(result.len(), 2);
        if result.len() == 2 {
            assert_eq!(result[0].text, "令和元年");
            assert_eq!(result[1].text, "平成31年");
        }
    }

    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("2020ねん");
        let result = converter.to_wareki_candidates(&input);
        assert_eq!(result.len(), 1);
        if result.len() == 1 {
            assert_eq!(result[0].text, "令和2年");
        }
    }

    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("2001ねん");
        let result = converter.to_wareki_candidates(&input);
        assert_eq!(result.len(), 1);
        if result.len() == 1 {
            assert_eq!(result[0].text, "平成13年");
        }
    }

    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("1945ねん");
        let result = converter.to_wareki_candidates(&input);
        assert_eq!(result.len(), 1);
        if result.len() == 1 {
            assert_eq!(result[0].text, "昭和20年");
        }
    }

    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("1869ねん");
        let result = converter.to_wareki_candidates(&input);
        assert_eq!(result.len(), 1);
        if result.len() == 1 {
            assert_eq!(result[0].text, "明治2年");
        }
    }

    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("1911ねん");
        let result = converter.to_wareki_candidates(&input);
        assert_eq!(result.len(), 1);
        if result.len() == 1 {
            assert_eq!(result[0].text, "明治44年");
        }
    }

    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("9999ねん");
        let result = converter.to_wareki_candidates(&input);
        assert_eq!(result.len(), 1);
        if result.len() == 1 {
            assert_eq!(result[0].text, "令和7981年");
        }
    }

    // invalid cases
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("せいれき2001ねん");
        let result = converter.to_wareki_candidates(&input);
        assert!(result.is_empty());
    }
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("1582ねん");
        let result = converter.to_wareki_candidates(&input);
        assert!(result.is_empty());
    }
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("10000ねん");
        let result = converter.to_wareki_candidates(&input);
        assert!(result.is_empty());
    }
}

#[test]
fn test_wareki2_seireki() {
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = ComposingText::new(
            8,
            characters("れいわがんねん")
                .into_iter()
                .map(|c| InputElement::from_character(c, InputStyle::Direct))
                .collect(),
            "れいわがんねん".to_owned(),
        );
        let result = converter.to_seireki_candidates(&input);
        assert_eq!(result.len(), 1);
        if result.len() == 1 {
            assert_eq!(result[0].text, "2019年");
        }
    }

    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = ComposingText::new(
            8,
            characters("れいわ1ねん")
                .into_iter()
                .map(|c| InputElement::from_character(c, InputStyle::Direct))
                .collect(),
            "れいわ1ねん".to_owned(),
        );
        let result = converter.to_seireki_candidates(&input);
        assert_eq!(result.len(), 1);
        if result.len() == 1 {
            assert_eq!(result[0].text, "2019年");
        }
    }

    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = ComposingText::new(
            8,
            characters("しょうわ25ねん")
                .into_iter()
                .map(|c| InputElement::from_character(c, InputStyle::Direct))
                .collect(),
            "しょうわ25ねん".to_owned(),
        );
        let result = converter.to_seireki_candidates(&input);
        assert_eq!(result.len(), 1);
        if result.len() == 1 {
            assert_eq!(result[0].text, "1950年");
        }
    }

    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = ComposingText::new(
            8,
            characters("めいじ9ねん")
                .into_iter()
                .map(|c| InputElement::from_character(c, InputStyle::Direct))
                .collect(),
            "めいじ9ねん".to_owned(),
        );
        let result = converter.to_seireki_candidates(&input);
        assert_eq!(result.len(), 1);
        if result.len() == 1 {
            assert_eq!(result[0].text, "1876年");
        }
    }

    // invalid cases
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("れいわ100ねん");
        let result = converter.to_seireki_candidates(&input);
        assert!(result.is_empty());
    }
    {
        let converter = KanaKanjiConverter::without_dictionary();
        let input = make_direct_input("けいおう5ねん");
        let result = converter.to_seireki_candidates(&input);
        assert!(result.is_empty());
    }
}
