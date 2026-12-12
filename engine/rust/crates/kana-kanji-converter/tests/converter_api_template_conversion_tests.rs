//! `Tests/KanaKanjiConverterModuleTests/ConverterAPI/TemplateConversionTests.swift` の移植（1 件）。期待値は元のまま。
//!
//! 元は `DateFormatter`（端末のカレンダー・ロケール）で今日の日付を作る。ここでは自前の `DateFormatter`（西暦・`yyyy年MM月dd日`）に、
//! 現在の時刻と端末のローカル時差を渡して作る。

use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Local, Offset};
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
    let offset = i64::from(Local::now().offset().fix().local_minus_utc());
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
    let today_string = today_string();

    {
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("きょう", &InputStyle::Direct);
        let results = converter.request_candidates(&c, &request_options());
        assert!(results.main_results.iter().any(|x| x.text == today_string));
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
        assert!(results.main_results.iter().any(|x| x.text == today_string));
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
