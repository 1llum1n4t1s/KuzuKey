//! `Tests/KanaKanjiConverterModuleWithDefaultDictionaryTests/ConverterTests/ConverterSessionTests.swift` の移植（3 件）。期待値は元のまま。
//!
//! 元の `KanaKanjiConverter.withDefaultDictionary()` は標準辞書の場所を直接渡して再現する。

use std::path::{Path, PathBuf};

use kana_kanji_converter::converter_api::convert_request_options::{
    TypoCorrectionMode, ZenzaiMode,
};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::{
    ConversionSessionError, ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage,
    PredictionMode,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::{ComposingText, InputStyle};

fn with_default_dictionary() -> KanaKanjiConverter {
    let url: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
    );
    KanaKanjiConverter::with_dictionary_url(&url, false)
}

fn request_options() -> ConvertRequestOptions {
    ConvertRequestOptions::new(
        10,
        PredictionMode::Disabled,
        PredictionMode::Disabled,
        KeyboardLanguage::JaJP,
        true,
        false,
        false,
        LearningType::Nothing,
        0,
        false,
        PathBuf::new(),
        PathBuf::new(),
        TextReplacer::empty(),
        Some(Vec::new()),
        ZenzaiMode::off(),
        false,
        false,
        TypoCorrectionMode::Disabled,
        None,
    )
}

#[test]
fn test_stop_composition_only_resets_active_session() {
    let mut converter = with_default_dictionary();
    let first_session = converter.create_session();
    let second_session = converter.create_session();

    converter
        .with_session(&first_session, |converter| converter.stop_composition())
        .expect("first session");

    let result = converter.with_session(&second_session, |converter| {
        let mut composing_text = ComposingText::default();
        composing_text.insert_str_at_cursor_position("あずーきー", &InputStyle::Direct);
        let _ = converter.request_candidates(&composing_text, &request_options());
    });
    assert!(result.is_ok());
}

#[test]
fn test_removed_session_cannot_be_selected() {
    let mut converter = with_default_dictionary();
    let removed_session = converter.create_session();
    let remaining_session = converter.create_session();

    converter.remove_session(&removed_session);

    assert_eq!(
        converter.with_session(&removed_session, |_| {}),
        Err(ConversionSessionError::UnknownSession(
            removed_session.clone()
        ))
    );
    assert!(converter.with_session(&remaining_session, |_| {}).is_ok());
}

#[test]
fn test_nested_session_selection_restores_outer_session() {
    let mut converter = with_default_dictionary();
    let outer_session = converter.create_session();
    let inner_session = converter.create_session();

    converter
        .with_session(&outer_session, |converter| {
            converter
                .with_session(&inner_session, |converter| converter.stop_composition())
                .expect("inner session");
            converter.stop_composition();
        })
        .expect("outer session");

    assert!(converter.with_session(&outer_session, |_| {}).is_ok());
    assert!(converter.with_session(&inner_session, |_| {}).is_ok());
}
