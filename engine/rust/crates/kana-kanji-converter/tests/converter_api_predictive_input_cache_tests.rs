//! `Tests/KanaKanjiConverterModuleTests/ConverterAPI/PredictiveInputCacheTests.swift` の移植（9 件）。期待値は元のまま。

use std::path::PathBuf;

use kana_kanji_converter::conversion_algorithms::{
    PredictiveInputCacheContext, PredictiveInputCacheEntry, StablePredictionCandidateCacheEntry,
};
use kana_kanji_converter::converter_api::convert_request_options::{
    ZenzaiV3DependentMode, ZenzaiVersionDependentMode,
};
use kana_kanji_converter::converter_api::{Candidate, KanaKanjiConverter};
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::input_management::{ComposingCount, ComposingText, InputStyle};
use swift_utils::{StringUtils, characters};

fn count_of(s: &str) -> isize {
    isize::try_from(characters(s).len()).unwrap_or(isize::MAX)
}

fn element(word: &str, ruby: &str) -> DicdataElement {
    DicdataElement::with_cid(
        word,
        ruby,
        CIDData::固有名詞.cid(),
        MIDData::一般.mid(),
        0.0,
        0.0,
        DicdataElementMetadata::EMPTY,
    )
}

fn make_candidate(text: &str) -> Candidate {
    Candidate::simple(
        text,
        0.0,
        ComposingCount::SurfaceCount(count_of(text)),
        MIDData::一般.mid(),
        vec![element(text, &text.to_katakana())],
    )
}

fn texts(candidates: &[Candidate]) -> Vec<String> {
    candidates.iter().map(|c| c.text.clone()).collect()
}

fn context(
    left: &str,
    style: InputStyle,
    v3: ZenzaiV3DependentMode,
) -> PredictiveInputCacheContext {
    PredictiveInputCacheContext {
        left_side_context: left.to_owned(),
        input_style: style,
        weight_url: PathBuf::from("/tmp/model.gguf"),
        version_dependent_config: ZenzaiVersionDependentMode::V3(v3),
    }
}

#[test]
fn test_accept_prediction_candidate_appends_remaining_reading() {
    let mut converter = KanaKanjiConverter::without_dictionary();
    let mut composing_text = ComposingText::default();
    composing_text.insert_str_at_cursor_position("ありが", &InputStyle::Direct);
    let accepted = converter
        .accept_prediction_candidate(&make_candidate("ありがとうございます"), &mut composing_text);
    assert!(accepted);
    assert_eq!(composing_text.convert_target(), "ありがとうございます");
}

#[test]
fn test_accept_prediction_candidate_replaces_pending_roman_suffix() {
    let mut converter = KanaKanjiConverter::without_dictionary();
    let mut composing_text = ComposingText::default();
    composing_text.insert_str_at_cursor_position("arigat", &InputStyle::Roman2Kana);
    assert_eq!(composing_text.convert_target(), "ありがt");
    let accepted =
        converter.accept_prediction_candidate(&make_candidate("ありがとう"), &mut composing_text);
    assert!(accepted);
    assert_eq!(composing_text.convert_target(), "ありがとう");
}

#[test]
fn test_accept_prediction_candidate_rejects_incompatible_candidate_without_mutation() {
    let mut converter = KanaKanjiConverter::without_dictionary();
    let mut composing_text = ComposingText::default();
    composing_text.insert_str_at_cursor_position("こんにちは", &InputStyle::Direct);
    let original = composing_text.clone();
    let accepted =
        converter.accept_prediction_candidate(&make_candidate("こんばんは"), &mut composing_text);
    assert!(!accepted);
    assert_eq!(composing_text.convert_target(), original.convert_target());
    assert_eq!(
        composing_text.convert_target_cursor_position(),
        original.convert_target_cursor_position()
    );
    let pieces = |c: &ComposingText| {
        c.input()
            .iter()
            .map(|e| e.piece.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(pieces(&composing_text), pieces(&original));
}

#[test]
fn test_remaining_prediction_returns_unconsumed_suffix() {
    let entry = PredictiveInputCacheEntry {
        context: context(
            "左文脈",
            InputStyle::Direct,
            ZenzaiV3DependentMode {
                topic: Some("swift".to_owned()),
                ..Default::default()
            },
        ),
        original_convert_target: "あ".to_owned(),
        suffix_count: 0,
        predicted_text: "いうえお".to_owned(),
    };
    assert_eq!(
        entry.remaining_prediction("あい", 10),
        Some("うえお".to_owned())
    );
    assert_eq!(
        entry.remaining_prediction("あいう", 1),
        Some("え".to_owned())
    );
}

#[test]
fn test_remaining_prediction_handles_roman2kana_insertion() {
    let entry = PredictiveInputCacheEntry {
        context: context("", InputStyle::Roman2Kana, ZenzaiV3DependentMode::default()),
        original_convert_target: "k".to_owned(),
        suffix_count: 1,
        predicted_text: "カナ".to_owned(),
    };
    assert_eq!(entry.remaining_prediction("か", 10), Some("ナ".to_owned()));
    assert_eq!(entry.remaining_prediction("かな", 10), None);
}

#[test]
fn test_remaining_prediction_returns_nil_when_current_input_diverges() {
    let entry = PredictiveInputCacheEntry {
        context: context(
            "",
            InputStyle::Direct,
            ZenzaiV3DependentMode {
                profile: Some("dev".to_owned()),
                ..Default::default()
            },
        ),
        original_convert_target: "あ".to_owned(),
        suffix_count: 0,
        predicted_text: "いう".to_owned(),
    };
    assert_eq!(entry.remaining_prediction("あか", 10), None);
    assert_eq!(entry.remaining_prediction("い", 10), None);
}

#[test]
fn test_stable_prediction_candidate_cache_keeps_prefix_compatible_candidates() {
    let entry = StablePredictionCandidateCacheEntry {
        original_convert_target: "あいうえおかきくk".to_owned(),
        suffix_count: 1,
        candidates: vec![
            make_candidate("あいうえおかきくけこ"),
            make_candidate("あいうえおかきくけど"),
            make_candidate("別候補"),
        ],
    };
    assert_eq!(
        texts(&entry.compatible_candidates("あいうえおかきくけ", "あいうえおかきくけ", &[])),
        vec![
            "あいうえおかきくけこ".to_owned(),
            "あいうえおかきくけど".to_owned()
        ]
    );
}

#[test]
fn test_stable_prediction_candidate_cache_uses_possible_nexts_for_roman_suffix() {
    let entry = StablePredictionCandidateCacheEntry {
        original_convert_target: "あいうえおかきくけ".to_owned(),
        suffix_count: 0,
        candidates: vec![
            make_candidate("あいうえおかきくけこ"),
            make_candidate("あいうえおかきくけど"),
        ],
    };
    assert_eq!(
        texts(&entry.compatible_candidates(
            "あいうえおかきくけk",
            "あいうえおかきくけ",
            &["こ".to_owned(), "か".to_owned()]
        )),
        vec!["あいうえおかきくけこ".to_owned()]
    );
}

#[test]
fn test_stable_prediction_candidate_cache_updates_composing_count_for_grown_direct_input() {
    let entry = StablePredictionCandidateCacheEntry {
        original_convert_target: "おはよ".to_owned(),
        suffix_count: 0,
        candidates: vec![Candidate::simple(
            "おはようございます",
            0.0,
            ComposingCount::SurfaceCount(3),
            MIDData::一般.mid(),
            vec![element("おはようございます", "オハヨウゴザイマス")],
        )],
    };
    let candidates = entry.compatible_candidates("おはよう", "おはよう", &[]);
    assert_eq!(texts(&candidates), vec!["おはようございます".to_owned()]);
    assert_eq!(
        candidates.first().map(|c| c.composing_count.clone()),
        Some(ComposingCount::SurfaceCount(4))
    );
}
