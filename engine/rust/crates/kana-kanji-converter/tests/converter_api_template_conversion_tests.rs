//! `Tests/KanaKanjiConverterModuleTests/ConverterAPI/TemplateConversionTests.swift` の移植（1 件）。期待値は元のまま。
//!
//! 元は `DateFormatter`（端末のカレンダー・ロケール）で今日の日付を作る。ここでは自前の `DateFormatter`（西暦・`yyyy年MM月dd日`）に、
//! 現在の時刻と端末のローカル時差を渡して作る。

use std::time::{SystemTime, UNIX_EPOCH};

use jiff::ZonedDateTime;
use kana_kanji_converter::converter_api::Candidate;
use kana_kanji_converter::converter_api::ConvertRequestOptions;
use kana_kanji_converter::converter_api::KanaKanjiConverter;
use kana_kanji_converter::converter_api::date_format::{
    CalendarIdentifier, DateFormatter, LocaleIdentifier,
};
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::input_management::{ComposingText, InputStyle};

fn request_options() -> ConvertRequestOptions {
    ConvertRequestOptions::default_options()
}

fn today_string() -> String {
    let formatter = DateFormatter::new(
        LocaleIdentifier::JaJP,
        CalendarIdentifier::Gregorian,
        "yyyy年MM月dd日",
    );
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    let offset = i64::from(ZonedDateTime::now().offset().seconds());
    formatter.string(seconds, offset)
}

#[test]
fn test_template_conversion() {
    let mut converter = KanaKanjiConverter::without_dictionary();
    let template =
        r#"<date format="yyyy年MM月dd日" type="western" language="ja_JP" delta="0" deltaunit="1">"#;
    converter.import_dynamic_user_dictionary(
        vec![DicdataElement::with_cid(
            template,
            "キョウ",
            CIDData::一般名詞.cid(),
            MIDData::一般.mid(),
            5.0,
            0.0,
            DicdataElementMetadata::EMPTY,
        )],
        Vec::new(),
    );
    // 変換の前後で日付が変わることがあるので、どちらの日付も許す
    let before = today_string();
    let is_today = |text: &str| text == before || text == today_string();

    {
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("きょう", &InputStyle::Direct);
        let results = converter.request_candidates(&c, &request_options());
        assert!(results.main_results.iter().any(|x| is_today(&x.text)));
        assert!(!results.main_results.iter().any(|x| x.text == template));
        assert!(
            !results
                .first_clause_results
                .iter()
                .any(|x| x.text == template)
        );
        converter.stop_composition();
    }

    {
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("kyou", &InputStyle::Roman2Kana);
        let results = converter.request_candidates(&c, &request_options());
        assert!(results.main_results.iter().any(|x| is_today(&x.text)));
        assert!(!results.main_results.iter().any(|x| x.text == template));
        assert!(
            !results
                .first_clause_results
                .iter()
                .any(|x| x.text == template)
        );
        converter.stop_composition();
    }
}

/// 不正なタグはユーザー辞書に登録できるので、panic せず文字のまま返す
#[test]
fn invalid_template_tags_are_left_as_text() {
    let date = |kind: &str, language: &str, delta: &str| {
        format!(
            r#"<date format="yyyy" type="{kind}" language="{language}" delta="{delta}" deltaunit="86400">"#
        )
    };
    let random = |kind: &str, value: &str| format!(r#"<random type="{kind}" value="{value}">"#);
    for tag in [
        date("lunar", "ja_JP", "0"),
        date("western", "fr_FR", "0"),
        date("western", "ja_JP", "9223372036854775807"),
        random("bool", "1,2"),
        random("int", "1"),
        random("int", ""),
        random("int", "6,1"),
        random("double", "1"),
        random("double", "a,1"),
        random("double", "nan,1"),
        random("double", "0,inf"),
        random("double", "1,0"),
    ] {
        assert_eq!(Candidate::parse_template_text(&tag), tag);
        // 不正なタグの後ろの正しいタグは展開する
        let followed = format!("{tag}{}", random("int", "3,3"));
        assert_eq!(Candidate::parse_template_text(&followed), format!("{tag}3"));
    }
}
