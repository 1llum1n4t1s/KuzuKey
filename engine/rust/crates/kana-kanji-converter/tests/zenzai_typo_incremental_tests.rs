//! `Tests/KanaKanjiConverterModuleTests/ConversionAlgorithms/ZenzaiTypoIncrementalTests.swift`（期待値は元のまま）
//!
//! `Dictionary(grouping: ..., by: \.self).mapValues(\.count)` は、`ZenzaiTypoCandidate` が `Hash` を持たないので、
//! 等しい候補の個数を `PartialEq` で数えて比べる（同じ比較）。

use kana_kanji_converter::conversion_algorithms::zenzai::zenz::zenz_compatible_input_language_model_context::ZenzCompatibleInputLanguageModelContext;
use kana_kanji_converter::conversion_algorithms::zenzai::zenz::zenzai_typo_candidate_generator::{
    ExperimentalTypoCorrectionConfig, TypoCorrectionLanguageModel, ZenzaiTypoCandidate,
    ZenzaiTypoCandidateGenerator, ZenzaiTypoGenerationCache,
};
use kana_kanji_converter::input_management::{ComposingText, InputStyle, InputTableID};
use std::collections::HashSet;
use swift_utils::{Character, characters};

fn counts_by_content(candidates: &[ZenzaiTypoCandidate]) -> Vec<(ZenzaiTypoCandidate, usize)> {
    let mut groups: Vec<(ZenzaiTypoCandidate, usize)> = Vec::new();
    for candidate in candidates {
        if let Some(group) = groups.iter_mut().find(|group| group.0 == *candidate) {
            group.1 += 1;
        } else {
            groups.push((candidate.clone(), 1));
        }
    }
    groups
}

fn assert_equivalent_candidate_ranking(
    incremental: &[ZenzaiTypoCandidate],
    full: &[ZenzaiTypoCandidate],
    message: &str,
) {
    let incremental_scores: Vec<f32> = incremental
        .iter()
        .map(|candidate| candidate.score)
        .collect();
    let full_scores: Vec<f32> = full.iter().map(|candidate| candidate.score).collect();
    assert_eq!(
        incremental_scores, full_scores,
        "{message}: score ranking differs"
    );
    let incremental_groups = counts_by_content(incremental);
    let full_groups = counts_by_content(full);
    assert_eq!(
        incremental_groups.len(),
        full_groups.len(),
        "{message}: candidate contents differ"
    );
    for (candidate, count) in &incremental_groups {
        let other = full_groups.iter().find(|group| group.0 == *candidate);
        assert_eq!(
            other.map(|group| group.1),
            Some(*count),
            "{message}: candidate contents differ"
        );
    }
}

struct DeterministicCharacterContext {
    characters: Vec<Character>,
    token_ids: std::collections::HashMap<Character, i64>,
}

impl DeterministicCharacterContext {
    fn new() -> Self {
        let mut chars: Vec<Character> = Vec::new();
        let mut seen: HashSet<Character> = HashSet::new();
        for character in characters(
            "?abcdefghijklmnopqrstuvwxyzアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲンッャュョー；",
        ) {
            if seen.insert(character.clone()) {
                chars.push(character);
            }
        }
        let token_ids = chars
            .iter()
            .enumerate()
            .map(|(offset, element)| (element.clone(), i64::try_from(offset).unwrap_or(0)))
            .collect();
        Self {
            characters: chars,
            token_ids,
        }
    }
}

impl ZenzCompatibleInputLanguageModelContext for DeterministicCharacterContext {
    fn vocab_size(&self) -> usize {
        self.characters.len()
    }

    fn encode_raw(&self, text: &str) -> Vec<i64> {
        characters(text)
            .iter()
            .map(|character| self.token_ids.get(character).copied().unwrap_or(0))
            .collect()
    }

    fn token_to_single_character(&self, token_id: i64) -> Option<Character> {
        usize::try_from(token_id)
            .ok()
            .and_then(|index| self.characters.get(index))
            .cloned()
    }

    fn next_log_probs(
        &mut self,
        prompt_token_ids: &[i64],
        emitted_token_ids: &[i64],
    ) -> Option<Vec<f32>> {
        let previous = emitted_token_ids
            .last()
            .or_else(|| prompt_token_ids.last())
            .copied()
            .unwrap_or(0);
        let emitted_count = i64::try_from(emitted_token_ids.len()).unwrap_or(0);
        Some(
            (0..self.characters.len())
                .map(|token_id| {
                    let token_id = i64::try_from(token_id).unwrap_or(0);
                    #[expect(
                        clippy::cast_precision_loss,
                        reason = "Swift の Float(Int) と同じ変換（値は 101 未満）"
                    )]
                    let numerator =
                        ((token_id * 17 + previous * 7 + emitted_count * 13) % 101) as f32;
                    -numerator / 10.0
                })
                .collect(),
        )
    }
}

#[test]
fn test_incremental_checkpoint_matches_full_search_exactly() {
    let scenarios: [(&str, InputStyle); 3] = [
        ("かなかんじへんかん", InputStyle::Direct),
        ("konobunshou", InputStyle::Roman2Kana),
        ("konobjxp", InputStyle::Mapped(InputTableID::DefaultAZIK)),
    ];
    let mut context = DeterministicCharacterContext::new();
    let config = ExperimentalTypoCorrectionConfig::new(
        TypoCorrectionLanguageModel::Zenz,
        8,
        16,
        5,
        None,
        2.0,
        3.0,
        2.0,
    );

    for (input, input_style) in &scenarios {
        let mut incremental_cache = ZenzaiTypoGenerationCache::default();
        let mut full_cache = ZenzaiTypoGenerationCache::default();
        let mut full_config = config.clone();
        full_config.uses_incremental_checkpoint = false;
        let mut composing_text = ComposingText::default();
        for (typed_count, character) in characters(input).iter().enumerate() {
            composing_text.insert_str_at_cursor_position(character.as_str(), input_style);
            let incremental = ZenzaiTypoCandidateGenerator::generate(
                &mut context,
                "一致検証",
                &composing_text,
                input_style,
                &config,
                &mut incremental_cache,
            );
            let full = ZenzaiTypoCandidateGenerator::generate(
                &mut context,
                "一致検証",
                &composing_text,
                input_style,
                &full_config,
                &mut full_cache,
            );
            // Candidate generation ranks only by score. Candidates with exactly equal scores
            // may therefore exchange positions when Dictionary's randomized iteration order
            // differs between the incremental and full-search caches. Preserve the meaningful
            // contract here: identical score ranks and identical candidate contents, including
            // multiplicity, while allowing permutations only within equal-score ranks.
            assert_equivalent_candidate_ranking(
                &incremental,
                &full,
                &format!(
                    "incremental search diverged for style={input_style:?}, input={}",
                    characters(input)
                        .iter()
                        .take(typed_count + 1)
                        .map(Character::as_str)
                        .collect::<String>()
                ),
            );
        }
    }
}
