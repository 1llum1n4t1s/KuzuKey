//! `Tests/KanaKanjiConverterModuleWithDefaultDictionaryTests/ScenarioTests/ScenarioTests.swift` の移植（3 件）。期待値は元のまま。
//!
//! 元の `AncoSession(defaultDictionaryRequestOptions:)`・`TextReplacer.withDefaultEmojiDictionary()` は、
//! 標準辞書・絵文字辞書（Windows では `emoji_all_E16.0.txt`）の場所を直接渡して再現する。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use std::path::{Path, PathBuf};

use kana_kanji_converter::converter_api::convert_request_options::{
    Metadata, TypoCorrectionMode, ZenzaiMode,
};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::session::{AncoSession, AncoSessionRequest};
use kana_kanji_converter::converter_api::{
    ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::InputStyle;

fn storage(sub: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary")
        .join(sub)
}

fn make_session() -> AncoSession {
    let request_options = ConvertRequestOptions::new(
        10,
        PredictionMode::AutoMix,
        PredictionMode::Disabled,
        KeyboardLanguage::JaJP,
        false,
        false,
        false,
        LearningType::Nothing,
        65536,
        false,
        PathBuf::new(),
        PathBuf::new(),
        TextReplacer::new(|| {
            storage("azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E16.0.txt")
        }),
        Some(KanaKanjiConverter::default_special_candidate_providers()),
        ZenzaiMode::off(),
        false,
        false,
        TypoCorrectionMode::Automatic,
        Some(Metadata::new("scenario test")),
    );
    AncoSession::new(
        KanaKanjiConverter::with_dictionary_url(
            &storage("azooKey_dictionary_storage/Dictionary"),
            false,
        ),
        request_options,
        InputStyle::Direct,
        1,
        "main",
        false,
        &[],
    )
}

fn set_config(key: &str, value: &str) -> AncoSessionRequest {
    AncoSessionRequest::SetConfig {
        key: key.to_owned(),
        value: value.to_owned(),
    }
}

fn prepare_session(prediction_mode: &str, view: Option<&str>) -> AncoSession {
    let roman_sequence_to_stable_prediction = [
        "a", "i", "u", "e", "o", "k", "a", "k", "i", "k", "u", "k", "e",
    ];
    let mut session = make_session();
    session
        .execute(set_config("inputStyle", "roman2kana"))
        .expect("inputStyle");
    if prediction_mode != "automix" {
        session
            .execute(set_config("predictionMode", prediction_mode))
            .expect("predictionMode");
    }
    for input in roman_sequence_to_stable_prediction {
        session
            .execute(AncoSessionRequest::Input(input.to_owned()))
            .expect("input");
    }
    if let Some(view) = view {
        session.execute(set_config("view", view)).expect("view");
    }
    session
}

fn assert_stable_prediction_present(session: &AncoSession, message: &str) {
    let stable_prediction_target = "あいうえおかきくけこ";
    assert!(
        session
            .last_candidates()
            .iter()
            .any(|c| c.text == stable_prediction_target),
        "{message}, got: {:?}",
        session
            .last_candidates()
            .iter()
            .map(|c| c.text.clone())
            .collect::<Vec<_>>()
    );
}

#[test]
fn test_roman2_kana_prediction_stability_keeps_keko_through_unresolved_suffix() {
    let stable_prediction_target = "あいうえおかきくけこ";
    let mut session = prepare_session("automix", None);

    assert_eq!(
        session.composing_text().convert_target(),
        "あいうえおかきくけ"
    );
    assert_eq!(
        session.last_candidates().first().map(|c| c.text.as_str()),
        Some(stable_prediction_target)
    );

    session
        .execute(AncoSessionRequest::Input("k".to_owned()))
        .expect("input");

    assert_eq!(
        session.composing_text().convert_target(),
        "あいうえおかきくけk"
    );
    assert_stable_prediction_present(
        &session,
        "expected stable prediction candidate to survive for unresolved suffix",
    );
}

#[test]
fn test_prediction_view_keeps_stable_prediction_results_through_unresolved_suffix() {
    let mut session = prepare_session("automix", Some("prediction"));

    assert_stable_prediction_present(
        &session,
        "expected prediction view to include stable prediction candidate",
    );

    session
        .execute(AncoSessionRequest::Input("k".to_owned()))
        .expect("input");

    assert_eq!(
        session.composing_text().convert_target(),
        "あいうえおかきくけk"
    );
    assert_stable_prediction_present(
        &session,
        "expected prediction view to keep stable prediction candidate through unresolved suffix",
    );
}

#[test]
fn test_manual_mix_prediction_view_keeps_stable_prediction_results_through_unresolved_suffix() {
    let mut session = prepare_session("manualmix", Some("prediction"));

    assert_stable_prediction_present(
        &session,
        "expected manualmix prediction view to include stable prediction candidate",
    );

    session
        .execute(AncoSessionRequest::Input("k".to_owned()))
        .expect("input");

    assert_eq!(
        session.composing_text().convert_target(),
        "あいうえおかきくけk"
    );
    assert_stable_prediction_present(
        &session,
        "expected manualmix prediction view to keep stable prediction candidate through unresolved suffix",
    );
}
