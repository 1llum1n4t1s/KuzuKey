//! `Tests/KanaKanjiConverterModuleTests/ConversionAlgorithms/ZenzPromptBuilderTests.swift`（期待値は元のまま）
//!
//! 移していないテスト（`KanaKanjiConverter` の `zenzaiMemoizationCache` が必要なもの。converter_api の
//! zenzai 部分が仮置きの間は移せない）:
//! - `testZenzaiMemoizationCacheSurvivesStopComposition`
//! - `testZenzaiMemoizationCacheIsScopedToConverterAndCanBePurged`

use kana_kanji_converter::conversion_algorithms::Kana2Kanji;
use kana_kanji_converter::conversion_algorithms::zenzai::PrefixConstraint;
use kana_kanji_converter::conversion_algorithms::zenzai::zenz::zenz_candidate_evaluator::{
    CandidateEvaluationResult, CandidateSegment, ZenzCandidateEvaluator, ZenzEvaluationCache,
    ZenzEvaluationCacheKey,
};
use kana_kanji_converter::conversion_algorithms::zenzai::zenz::zenz_context::{
    ZenzContext, ZenzDraftConversion, ZenzDraftConversionCache, ZenzDraftConversionCacheKey,
    ZenzResolvedConversion, ZenzResolvedConversionCacheKey, ZenzResolvedLatticeHead,
    ZenzaiMemoizationCache,
};
use kana_kanji_converter::conversion_algorithms::zenzai::zenz::zenz_prompt_builder::ZenzPromptBuilder;
use kana_kanji_converter::converter_api::convert_request_options::{
    ZenzaiV2DependentMode, ZenzaiV3DependentMode, ZenzaiVersionDependentMode,
};
use kana_kanji_converter::converter_api::{Candidate, KeyboardLanguage};
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::input_management::{
    ComposingCount, ComposingText, InputElement, InputStyle,
};
use swift_utils::Character;

fn element(
    word: &str,
    ruby: &str,
    cid: CIDData,
    metadata: DicdataElementMetadata,
) -> DicdataElement {
    DicdataElement::with_cid(
        word,
        ruby,
        cid.cid(),
        MIDData::一般.mid(),
        0.0,
        0.0,
        metadata,
    )
}

fn v3(mode: ZenzaiV3DependentMode) -> ZenzaiVersionDependentMode {
    ZenzaiVersionDependentMode::V3(mode)
}

#[test]
fn test_typo_correction_prompt_prefix_without_left_context_uses_only_input_tag() {
    let prompt = ZenzPromptBuilder::typo_correction_prompt_prefix("");
    assert_eq!(prompt, "\u{EE00}");
}

#[test]
fn test_input_prediction_prompt_v3_builds_prompt_with_conditions_and_trimmed_context() {
    let mode = ZenzaiV3DependentMode {
        profile: Some("profile".to_string()),
        topic: Some("topic".to_string()),
        style: Some("style".to_string()),
        preference: Some("preference".to_string()),
        left_side_context: None,
        right_side_context: Some("uvwxyz".to_string()),
        max_left_side_context_length: Some(2),
        max_right_side_context_length: Some(3),
        ..ZenzaiV3DependentMode::default()
    };
    let prompt = ZenzPromptBuilder::input_prediction_prompt("abcdef", "かんじ", &v3(mode));

    assert_eq!(
        prompt.as_deref(),
        Some(
            "\u{EE03}profile\u{EE04}topic\u{EE05}style\u{EE06}preference\u{EE02}ef\u{EE07}uvw\u{EE00}カンジ"
        )
    );
}

#[test]
fn test_candidate_evaluation_prompt_v3_builds_prompt_with_right_context_without_left_context() {
    let mode = ZenzaiV3DependentMode {
        right_side_context: Some("abcdef".to_string()),
        max_right_side_context_length: Some(2),
        ..ZenzaiV3DependentMode::default()
    };
    let prompt = ZenzPromptBuilder::candidate_evaluation_prompt("ハシ", None, "", &v3(mode));

    assert_eq!(prompt, "\u{EE07}ab\u{EE00}ハシ\u{EE01}");
}

#[test]
fn test_candidate_evaluation_prompt_v3_does_not_insert_alignment_separator_by_default() {
    let prompt = ZenzPromptBuilder::candidate_evaluation_prompt(
        "ハシ",
        Some(1),
        "",
        &v3(ZenzaiV3DependentMode::default()),
    );

    assert_eq!(prompt, "\u{EE00}ハシ\u{EE01}");
}

#[test]
fn test_candidate_evaluation_prompt_v3_inserts_alignment_separator_at_cursor_when_enabled() {
    let prompt = ZenzPromptBuilder::candidate_evaluation_prompt(
        "ハシ",
        Some(1),
        "",
        &v3(ZenzaiV3DependentMode {
            enable_alignment_separator: true,
            ..ZenzaiV3DependentMode::default()
        }),
    );

    assert_eq!(prompt, "\u{EE00}ハ\u{EE08}シ\u{EE01}");
}

#[test]
fn test_candidate_evaluation_prompt_v2_ignores_alignment_cursor() {
    let prompt = ZenzPromptBuilder::candidate_evaluation_prompt(
        "ハシ",
        Some(1),
        "",
        &ZenzaiVersionDependentMode::V2(ZenzaiV2DependentMode::default()),
    );

    assert_eq!(prompt, "\u{EE00}ハシ\u{EE01}");
}

#[test]
fn test_candidate_evaluation_prompt_v2_builds_prompt_with_dictionary_and_profile() {
    let mode = ZenzaiV2DependentMode {
        profile: Some("profile".to_string()),
        left_side_context: Some("abcdef".to_string()),
        max_left_side_context_length: Some(3),
    };
    let prompt = ZenzPromptBuilder::candidate_evaluation_prompt(
        "ヘンカン",
        None,
        "単語(たんご)",
        &ZenzaiVersionDependentMode::V2(mode),
    );

    assert_eq!(
        prompt,
        "\u{EE00}ヘンカン\u{EE02}辞書:単語(たんご)・プロフィール:profile・発言:def\u{EE01}"
    );
}

#[test]
fn test_candidate_evaluation_prompt_v3_omits_dictionary() {
    let prompt = ZenzPromptBuilder::candidate_evaluation_prompt(
        "ヘンカン",
        None,
        "単語(たんご)",
        &v3(ZenzaiV3DependentMode {
            profile: Some("profile".to_string()),
            ..ZenzaiV3DependentMode::default()
        }),
    );

    assert_eq!(prompt, "\u{EE03}profile\u{EE00}ヘンカン\u{EE01}");
}

#[test]
fn test_candidate_text_for_evaluation_v3_does_not_append_alignment_separator_by_default() {
    let text = ZenzCandidateEvaluator::candidate_text_for_evaluation(
        "葉",
        "ハシ",
        Some(1),
        &v3(ZenzaiV3DependentMode::default()),
    );

    assert_eq!(text, "葉");
}

#[test]
fn test_candidate_text_for_evaluation_v3_appends_alignment_separator_when_enabled() {
    let text = ZenzCandidateEvaluator::candidate_text_for_evaluation(
        "葉",
        "ハシ",
        Some(1),
        &v3(ZenzaiV3DependentMode {
            enable_alignment_separator: true,
            ..ZenzaiV3DependentMode::default()
        }),
    );

    assert_eq!(text, "葉\u{EE08}");
}

#[test]
fn test_dropping_fixed_data_keeps_element_crossing_fixed_boundary() {
    let crossing_element = element(
        "←の",
        "ヒダリノ",
        CIDData::一般名詞,
        DicdataElementMetadata::IS_FROM_USER_DICTIONARY,
    );
    let trailing_element = element(
        "候補",
        "コウホ",
        CIDData::一般名詞,
        DicdataElementMetadata::EMPTY,
    );

    let result = ZenzCandidateEvaluator::dropping_fixed_data(
        &[crossing_element.clone(), trailing_element.clone()],
        "←".len(),
    );

    assert_eq!(result, vec![crossing_element, trailing_element]);
}

#[test]
fn test_dropping_fixed_data_drops_elements_covered_by_fixed_prefix() {
    let fixed_element = element(
        "←",
        "ヒダリ",
        CIDData::一般名詞,
        DicdataElementMetadata::EMPTY,
    );
    let trailing_element = element("の", "ノ", CIDData::一般名詞, DicdataElementMetadata::EMPTY);

    let result = ZenzCandidateEvaluator::dropping_fixed_data(
        &[fixed_element, trailing_element.clone()],
        "←".len(),
    );

    assert_eq!(result, vec![trailing_element]);
}

#[test]
fn test_user_word_continuations_marks_tokens_inside_user_words() {
    let user_word = element(
        "桐谷奏",
        "キリタニカナデ",
        CIDData::固有名詞,
        DicdataElementMetadata::IS_FROM_USER_DICTIONARY,
    );
    let learned_word = element(
        "莉央",
        "リオ",
        CIDData::固有名詞,
        DicdataElementMetadata::IS_LEARNED,
    );
    let trailing_element = element("と", "ト", CIDData::一般名詞, DicdataElementMetadata::EMPTY);

    // 桐 / 谷奏 / と / 莉 / 央
    let result = ZenzCandidateEvaluator::user_word_continuations(
        &[user_word.clone(), trailing_element, learned_word],
        "桐谷奏と莉央",
        &[3, 6, 3, 3, 3],
        str::to_string,
    );
    assert_eq!(result, vec![false, true, false, false, true]);

    // 単語の表記を連結したものが候補の表記と一致しない場合は判定しない
    let mismatched = ZenzCandidateEvaluator::user_word_continuations(
        &[user_word],
        "←桐谷奏",
        &[3, 3, 6],
        str::to_string,
    );
    assert_eq!(mismatched, vec![false, false, false]);
}

#[test]
fn test_zenzai_lattice_input_data_uses_prefix_for_non_end_cursor() {
    let input = ComposingText::new(
        1,
        vec![
            InputElement::from_character(Character::from_char('は'), InputStyle::Direct),
            InputElement::from_character(Character::from_char('し'), InputStyle::Direct),
        ],
        "はし".to_string(),
    );

    let lattice_input = Kana2Kanji::zenzai_lattice_input_data(&input);

    assert_eq!(lattice_input.convert_target(), "は");
    assert_eq!(lattice_input.convert_target_cursor_position(), 1);
    assert_eq!(Kana2Kanji::zenzai_input_cursor_position(&input), Some(1));
}

#[test]
fn test_zenz_constraint_with_alignment_separator_becomes_eos_prefix_constraint() {
    let constraint =
        Kana2Kanji::normalized_zenz_constraint("橋\u{EE08}".as_bytes(), false, true, None);

    assert_eq!(
        constraint,
        PrefixConstraint::new("橋".as_bytes().to_vec(), true, true, None)
    );
}

fn evaluation_key(prompt: &str) -> ZenzEvaluationCacheKey {
    ZenzEvaluationCacheKey {
        prompt: prompt.to_string(),
        candidate_text_for_evaluation: "候補".to_string(),
        original_candidate_text: "候補".to_string(),
        prefix_constraint: PrefixConstraint::from_bytes(Vec::new()),
        kept_katakana_words: Vec::new(),
        request_rich_candidates: false,
        reuses_addressed_prefix: false,
        candidate_segments: vec![CandidateSegment {
            word: "候補".to_string(),
            ruby: "コウホ".to_string(),
            is_learned: false,
            is_from_user_dictionary: false,
        }],
    }
}

fn whole_result(text: &str) -> CandidateEvaluationResult {
    CandidateEvaluationResult::WholeResult(text.to_string())
}

#[test]
fn test_zenz_evaluation_cache_evicts_least_recently_used_entry() {
    let cache = ZenzEvaluationCache::new(2);
    let first = evaluation_key("first");
    let second = evaluation_key("second");
    let third = evaluation_key("third");

    cache.insert(whole_result("first"), first.clone());
    cache.insert(whole_result("second"), second.clone());
    assert_eq!(cache.value(&first), Some(whole_result("first")));

    cache.insert(whole_result("third"), third.clone());

    assert_eq!(cache.value(&second), None);
    assert_eq!(cache.value(&first), Some(whole_result("first")));
    assert_eq!(cache.value(&third), Some(whole_result("third")));
}

fn draft_key(target: &str) -> ZenzDraftConversionCacheKey {
    ZenzDraftConversionCacheKey {
        input: Vec::new(),
        convert_target: target.to_string(),
        convert_target_cursor_position: None,
        keyboard_language: KeyboardLanguage::JaJP,
        version_dependent_config: v3(ZenzaiV3DependentMode::default()),
        prefix_constraint: PrefixConstraint::from_bytes(Vec::new()),
    }
}

#[test]
fn test_zenz_draft_conversion_cache_evicts_least_recently_used_entry() {
    let cache = ZenzDraftConversionCache::new(2);
    let value = ZenzDraftConversion {
        result_prevs: Vec::new(),
        result_lattice_head: ZenzResolvedLatticeHead::new(Vec::new()).into(),
    };
    let first = draft_key("first");
    let second = draft_key("second");
    let third = draft_key("third");

    cache.insert(value.clone(), first.clone());
    cache.insert(value.clone(), second.clone());
    assert!(cache.value(&first).is_some());

    cache.insert(value, third.clone());

    assert!(cache.value(&second).is_none());
    assert!(cache.value(&first).is_some());
    assert!(cache.value(&third).is_some());
}

#[test]
fn test_zenzai_memoization_caches_do_not_share_entries() {
    let first_cache = ZenzaiMemoizationCache::default();
    let second_cache = ZenzaiMemoizationCache::default();
    let evaluation_key = evaluation_key("prompt");
    let draft_key = draft_key("こうほ");
    let resolved_key = ZenzResolvedConversionCacheKey {
        input: Vec::new(),
        convert_target: "こうほ".to_string(),
        convert_target_cursor_position: None,
        keyboard_language: KeyboardLanguage::JaJP,
        version_dependent_config: v3(ZenzaiV3DependentMode::default()),
        prefix_constraint: PrefixConstraint::from_bytes(Vec::new()),
        inference_limit: 1,
    };
    let lattice_head = std::sync::Arc::new(ZenzResolvedLatticeHead::new(Vec::new()));
    let draft = ZenzDraftConversion {
        result_prevs: Vec::new(),
        result_lattice_head: lattice_head.clone(),
    };
    let candidate = Candidate::new(
        "候補",
        0.0,
        ComposingCount::InputCount(0),
        0,
        Vec::new(),
        true,
        true,
    );
    let resolved = ZenzResolvedConversion {
        result_prevs: Vec::new(),
        result_lattice_head: lattice_head,
        prefix_constraint: PrefixConstraint::from_bytes(Vec::new()),
        satisfying_candidate: candidate,
    };

    first_cache.cache_evaluation(whole_result("cached"), evaluation_key.clone());
    first_cache.cache_draft_conversion(draft, draft_key.clone());
    first_cache.cache_resolved_conversion(resolved, resolved_key.clone());
    first_cache.cache_evaluation_prompt_tokens(vec![1, 2, 3], "prompt");

    assert_eq!(
        first_cache.cached_evaluation(&evaluation_key),
        Some(whole_result("cached"))
    );
    assert!(first_cache.cached_draft_conversion(&draft_key).is_some());
    assert!(
        first_cache
            .cached_resolved_conversion(&resolved_key)
            .is_some()
    );
    assert_eq!(
        first_cache.cached_evaluation_prompt_tokens("prompt"),
        Some(vec![1, 2, 3])
    );
    assert_eq!(second_cache.cached_evaluation(&evaluation_key), None);
    assert!(second_cache.cached_draft_conversion(&draft_key).is_none());
    assert!(
        second_cache
            .cached_resolved_conversion(&resolved_key)
            .is_none()
    );
    assert_eq!(second_cache.cached_evaluation_prompt_tokens("prompt"), None);
}

#[test]
fn test_zenz_inference_thread_count_uses_performance_cluster_on_darwin() {
    assert_eq!(ZenzContext::select_inference_thread_count(10, Some(6)), 6);
}

#[test]
fn test_zenz_inference_thread_count_falls_back_when_performance_cluster_is_unavailable() {
    assert_eq!(ZenzContext::select_inference_thread_count(8, None), 6);
    assert_eq!(ZenzContext::select_inference_thread_count(2, None), 2);
}
