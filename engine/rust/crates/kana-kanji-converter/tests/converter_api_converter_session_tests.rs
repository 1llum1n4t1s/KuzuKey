//! `Tests/KanaKanjiConverterModuleWithDefaultDictionaryTests/ConverterTests/ConverterSessionTests.swift` の移植（3 件）。期待値は元のまま。
//!
//! 元の `KanaKanjiConverter.withDefaultDictionary()` は標準辞書の場所を直接渡して再現する。

#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。作ったばかりのセッションで、失敗したらテストが失敗してよい"
)]

use std::path::{Path, PathBuf};

use kana_kanji_converter::converter_api::convert_request_options::{
    TypoCorrectionMode, ZenzaiMode,
};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::{
    ConversionSessionError, ConversionSessionID, ConvertRequestOptions, KanaKanjiConverter,
    KeyboardLanguage, PredictionMode,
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

/// 打ちかけの打鍵で前の予測候補が残るのは、そのセッションに前の打鍵の状態があるときだけ。
const STABLE_PREDICTION: &str = "あいうえおかきくけこ";

fn prediction_options() -> ConvertRequestOptions {
    let mut options = request_options();
    options.require_japanese_prediction = PredictionMode::AutoMix;
    options
}

fn type_keys(converter: &mut KanaKanjiConverter, text: &mut ComposingText, keys: &str) -> bool {
    let mut found = false;
    for key in keys.chars() {
        text.insert_str_at_cursor_position(&key.to_string(), &InputStyle::Roman2Kana);
        found = converter
            .request_candidates(text, &prediction_options())
            .main_results
            .iter()
            .any(|c| c.text == STABLE_PREDICTION);
    }
    found
}

/// 予測候補が出るところまで打ったセッション
fn typed_session(converter: &mut KanaKanjiConverter) -> (ConversionSessionID, ComposingText) {
    let session = converter.create_session();
    let mut text = ComposingText::default();
    let found = converter
        .with_session(&session, |converter| {
            type_keys(converter, &mut text, "aiueokakikuke")
        })
        .expect("session");
    assert!(found);
    (session, text)
}

/// 続けて `k` を打っても、前の予測候補が残るか
fn keeps_prediction(
    converter: &mut KanaKanjiConverter,
    (session, mut text): (ConversionSessionID, ComposingText),
) -> bool {
    converter
        .with_session(&session, |converter| type_keys(converter, &mut text, "k"))
        .expect("session")
}

#[test]
fn test_stop_composition_only_resets_active_session() {
    let mut converter = with_default_dictionary();
    let first = typed_session(&mut converter);
    let second = typed_session(&mut converter);

    converter
        .with_session(&first.0, |converter| converter.stop_composition())
        .expect("first session");

    assert!(!keeps_prediction(&mut converter, first));
    assert!(keeps_prediction(&mut converter, second));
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
    let outer = typed_session(&mut converter);
    let inner = typed_session(&mut converter);

    converter
        .with_session(&outer.0, |converter| {
            converter
                .with_session(&inner.0, |_| {})
                .expect("inner session");
            // 内側を抜けた後のリセットは、外側のセッションに効く
            converter.stop_composition();
        })
        .expect("outer session");

    assert!(!keeps_prediction(&mut converter, outer));
    assert!(keeps_prediction(&mut converter, inner));
}
