use std::sync::Arc;

use swift_utils::array_utils::has_prefix;
use swift_utils::{StringUtils, characters};

use super::zenz::zenz::Zenz;
use super::zenz::zenz_candidate_evaluator::{
    AlternativeConstraint, CandidateEvaluationResult, KeptKatakanaWord, PersonalizationModeTuple,
};
use super::zenz::zenz_context::{
    ZenzDraftConversion, ZenzDraftConversionCacheKey, ZenzResolvedConversion,
    ZenzResolvedConversionCacheKey, ZenzResolvedLatticeHead, ZenzResolvedLatticeNode,
    ZenzaiMemoizationCache,
};
use super::zenz::zenz_prompt_builder::ZenzPromptBuilder;
use super::{FixedPrefix, PrefixConstraint};
use crate::conversion_algorithms::kana2kanji::Kana2Kanji;
use crate::conversion_algorithms::lattice::{DualIndex, Lattice};
use crate::conversion_algorithms::lattice_node::{LatticeNode, LatticeNodeRef};
use crate::conversion_algorithms::registered_node::RegisteredNode;
use crate::converter_api::Candidate;
use crate::converter_api::convert_request_options::ZenzaiVersionDependentMode;
use crate::dictionary_management::dicdata_store_state::DicdataStoreState;
use crate::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use crate::input_management::{ComposingText, InputStyle};

use super::super::trap::{at_ref, unwrap_or_trap};

#[derive(Clone)]
pub struct ZenzaiCache {
    pub prefix_constraint: PrefixConstraint,
    pub satisfying_candidate: Option<Candidate>,
    pub evaluated_satisfying_candidate: Option<Candidate>,
    pub prefix_candidate: Option<Candidate>,
    pub input_data: ComposingText,
    cached_lattice: Option<Lattice>,
    cached_lattice_input_data: Option<ComposingText>,
}

impl std::fmt::Debug for ZenzaiCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZenzaiCache")
            .field("input_data", &self.input_data)
            .field("prefix_constraint", &self.prefix_constraint)
            .field("satisfying_candidate", &self.satisfying_candidate)
            .field(
                "evaluated_satisfying_candidate",
                &self.evaluated_satisfying_candidate,
            )
            .field("prefix_candidate", &self.prefix_candidate)
            .field("has_cached_lattice", &self.cached_lattice.is_some())
            .finish()
    }
}

pub(super) fn is_user_word(data: &crate::dictionary_management::entry::DicdataElement) -> bool {
    !(data.metadata
        & (DicdataElementMetadata::IS_LEARNED | DicdataElementMetadata::IS_FROM_USER_DICTIONARY))
        .is_empty()
}

enum NextAction {
    Return {
        constraint: PrefixConstraint,
        alternative_constraints: Vec<AlternativeConstraint>,
        satisfied: bool,
    },
    Continue,
    Retry(usize),
}

impl ZenzaiCache {
    #[must_use]
    pub fn new(
        input_data: ComposingText,
        constraint: PrefixConstraint,
        satisfying_candidate: Option<Candidate>,
        evaluated_satisfying_candidate: Option<Candidate>,
        prefix_candidate: Option<Candidate>,
    ) -> Self {
        Self::new_with_lattice(
            input_data,
            constraint,
            satisfying_candidate,
            evaluated_satisfying_candidate,
            prefix_candidate,
            None,
        )
    }

    #[must_use]
    pub fn new_with_lattice(
        input_data: ComposingText,
        constraint: PrefixConstraint,
        satisfying_candidate: Option<Candidate>,
        evaluated_satisfying_candidate: Option<Candidate>,
        prefix_candidate: Option<Candidate>,
        lattice: Option<Lattice>,
    ) -> Self {
        let cached_lattice_input_data = lattice.as_ref().map(|_| input_data.clone());
        Self {
            input_data,
            prefix_constraint: constraint,
            satisfying_candidate,
            evaluated_satisfying_candidate,
            prefix_candidate,
            cached_lattice: lattice,
            cached_lattice_input_data,
        }
    }

    pub(crate) fn forget_lattice(&mut self) {
        self.cached_lattice = None;
        self.cached_lattice_input_data = None;
    }

    #[must_use]
    pub fn updating_result(
        &self,
        new_input_data: &ComposingText,
        constraint: PrefixConstraint,
        satisfying_candidate: Candidate,
    ) -> Self {
        Self {
            input_data: new_input_data.clone(),
            prefix_constraint: constraint,
            satisfying_candidate: Some(satisfying_candidate.clone()),
            evaluated_satisfying_candidate: Some(satisfying_candidate),
            prefix_candidate: self.prefix_candidate_remaining_in(new_input_data),
            cached_lattice: self.cached_lattice.clone(),
            cached_lattice_input_data: self.cached_lattice_input_data.clone(),
        }
    }

    #[must_use]
    pub fn setting_prefix_candidate(&self, candidate: &Candidate) -> Self {
        Self {
            input_data: self.input_data.clone(),
            prefix_constraint: self.prefix_constraint.clone(),
            satisfying_candidate: Some(candidate.clone()),
            evaluated_satisfying_candidate: Some(candidate.clone()),
            prefix_candidate: Some(candidate.clone()),
            cached_lattice: self.cached_lattice.clone(),
            cached_lattice_input_data: self.cached_lattice_input_data.clone(),
        }
    }

    #[must_use]
    pub fn get_new_constraint(&self, new_input_data: &ComposingText) -> PrefixConstraint {
        self.fixing_prefix(
            &self.get_replaceable_constraint(new_input_data),
            new_input_data,
        )
    }

    #[must_use]
    pub fn prefix_candidate_remaining_in(
        &self,
        new_input_data: &ComposingText,
    ) -> Option<Candidate> {
        let prefix_candidate = self.prefix_candidate.as_ref()?;
        let ruby: String = prefix_candidate
            .data
            .iter()
            .map(|element| element.ruby.as_str())
            .collect();
        if !has_prefix(
            &characters(&new_input_data.convert_target().to_katakana()),
            &characters(&ruby),
        ) {
            return None;
        }
        Some(prefix_candidate.clone())
    }

    fn fixing_prefix(
        &self,
        constraint: &PrefixConstraint,
        new_input_data: &ComposingText,
    ) -> PrefixConstraint {
        let Some(prefix_candidate) = self.prefix_candidate_remaining_in(new_input_data) else {
            return constraint.clone();
        };
        let fixed: Vec<u8> = prefix_candidate
            .data
            .iter()
            .flat_map(|element| element.word.bytes())
            .collect();
        let ruby: String = prefix_candidate
            .data
            .iter()
            .map(|element| element.ruby.as_str())
            .collect();
        let fixed_prefix = FixedPrefix {
            byte_count: fixed.len(),
            ruby_count: characters(&ruby).len(),
        };
        if constraint.constraint.starts_with(&fixed) {
            let mut fixed_constraint = constraint.clone();
            fixed_constraint.fixed_prefix = Some(fixed_prefix);
            return fixed_constraint;
        }
        PrefixConstraint::new(fixed, false, false, Some(fixed_prefix))
    }

    #[must_use]
    pub fn get_display_constraint(&self, new_input_data: &ComposingText) -> PrefixConstraint {
        self.fixing_prefix(
            &self.replaceable_constraint(new_input_data, true),
            new_input_data,
        )
    }

    #[must_use]
    pub fn continues_with_pending_input(
        &self,
        new_input_data: &ComposingText,
        dropped_suffix_count: usize,
    ) -> bool {
        let reading = characters(new_input_data.convert_target());
        reading
            .get(..reading.len().saturating_sub(dropped_suffix_count))
            .is_some_and(|base| base == characters(self.input_data.convert_target()).as_slice())
    }

    #[must_use]
    pub fn for_pending_input(&self) -> Self {
        self.clone()
    }

    fn get_replaceable_constraint(&self, new_input_data: &ComposingText) -> PrefixConstraint {
        self.replaceable_constraint(new_input_data, false)
    }

    fn replaceable_constraint(
        &self,
        new_input_data: &ComposingText,
        keeps_last_word: bool,
    ) -> PrefixConstraint {
        if let Some(satisfying_candidate) = &self.satisfying_candidate {
            let mut current = characters(&new_input_data.convert_target().to_katakana());
            let mut words: Vec<&str> = Vec::new();
            for item in &satisfying_candidate.data {
                let ruby = characters(&item.ruby);
                if has_prefix(&current, &ruby) {
                    words.push(&item.word);
                    current.drain(..ruby.len().min(current.len()));
                }
            }
            if !keeps_last_word {
                words.pop();
            }
            PrefixConstraint::from_bytes(words.concat().into_bytes())
        } else if has_prefix(
            &characters(new_input_data.convert_target()),
            &characters(self.input_data.convert_target()),
        ) {
            PrefixConstraint::from_bytes(self.prefix_constraint.constraint.clone())
        } else {
            PrefixConstraint::from_bytes(Vec::new())
        }
    }

    pub fn get_preprocessed_lattice(
        &self,
        new_input_data: &ComposingText,
        kana_kanji: &mut Kana2Kanji,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Option<Lattice> {
        let (Some(cached_lattice), Some(cached_lattice_input_data)) =
            (&self.cached_lattice, &self.cached_lattice_input_data)
        else {
            return None;
        };

        if new_input_data.input() == cached_lattice_input_data.input()
            && new_input_data.convert_target() == cached_lattice_input_data.convert_target()
        {
            cached_lattice.reset_node_states();
            return Some(cached_lattice.clone());
        }

        Some(kana_kanji.build_lattice_with_incremental_cache(
            new_input_data,
            new_input_data.input().len(),
            characters(new_input_data.convert_target()).len(),
            Some((cached_lattice_input_data, cached_lattice)),
            dicdata_store_state,
        ))
    }
}

fn resolved_lattice_head(lattice: &Lattice) -> Arc<ZenzResolvedLatticeHead> {
    let nodes = lattice
        .at(DualIndex::BothIndex {
            input_index: 0,
            surface_index: 0,
        })
        .iter()
        .map(|node| {
            let node = node.lock();
            ZenzResolvedLatticeNode {
                data: node.data.clone(),
                range: node.range,
                one_off_katakana: node.one_off_katakana,
            }
        })
        .collect();
    Arc::new(ZenzResolvedLatticeHead::new(nodes))
}

fn restored_lattice(head: &ZenzResolvedLatticeHead, lattice_input_data: &ComposingText) -> Lattice {
    Lattice::with_raw_nodes(
        lattice_input_data.input().len(),
        characters(lattice_input_data.convert_target()).len(),
        vec![
            head.nodes
                .iter()
                .map(|node| {
                    let mut restored = LatticeNode::new(node.data.clone(), node.range);
                    restored.one_off_katakana = node.one_off_katakana;
                    restored
                })
                .collect::<Vec<LatticeNode>>(),
        ],
    )
}

fn is_latin_word(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_alphabetic()) && word.is_ascii()
}

fn is_japanese_word(element: &DicdataElement) -> bool {
    element
        .word
        .chars()
        .any(|c| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | '一'..='龯' | '々'))
}

fn is_katakana_word(element: &DicdataElement) -> bool {
    element.word == element.ruby
        && !element.word.is_empty()
        && element
            .word
            .chars()
            .all(|c| matches!(c, 'ァ'..='ヺ' | 'ー'))
}

fn can_split_word(element: &DicdataElement) -> bool {
    (is_latin_word(&element.word) || is_katakana_word(element)) && !is_user_word(element)
}

#[must_use]
pub fn word_split_by_model(draft: &Candidate, carried: &Candidate) -> Option<String> {
    let mut japanese_words: Vec<(usize, usize, &str)> = Vec::new();
    let mut start = 0_usize;
    for element in &draft.data {
        let end = start + characters(&element.ruby).len();
        if is_japanese_word(element) {
            japanese_words.push((start, end, &element.word));
        }
        start = end;
    }
    let mut text = String::new();
    let mut start = 0_usize;
    for element in &carried.data {
        let end = start + characters(&element.ruby).len();
        if can_split_word(element)
            && let Some(&(_, _, word)) = japanese_words
                .iter()
                .find(|&&(word_start, word_end, _)| word_start == start && end < word_end)
        {
            let restored = format!("{text}{word}");
            let original: String = carried.data.iter().map(|item| item.word.as_str()).collect();
            if !original.starts_with(&restored) {
                return Some(restored);
            }
        }
        text += &element.word;
        start = end;
    }
    None
}

fn kept_katakana_words(candidate: &Candidate, lattice: &Lattice) -> Vec<KeptKatakanaWord> {
    let mut words: Vec<(KeptKatakanaWord, &str)> = Vec::new();
    let mut byte_offset = 0_usize;
    for element in &candidate.data {
        if is_katakana_word(element) {
            let word = KeptKatakanaWord {
                byte_offset,
                latin_words: Vec::new(),
            };
            words.push((word, &element.ruby));
        }
        byte_offset += element.word.len();
    }
    if words.is_empty() {
        return Vec::new();
    }
    for nodes in lattice.iter() {
        for node in nodes.iter() {
            let node = node.lock();
            if !node
                .data
                .word
                .starts_with(|c: char| c.is_ascii_alphabetic())
            {
                continue;
            }
            let is_user_word = is_user_word(&node.data);
            for (word, ruby) in &mut words {
                if (node.data.ruby.starts_with(*ruby)
                    || (is_user_word && ruby.starts_with(&node.data.ruby)))
                    && !word.latin_words.contains(&node.data.word)
                {
                    word.latin_words.push(node.data.word.clone());
                }
            }
        }
    }
    words.into_iter().map(|(word, _)| word).collect()
}

pub(super) fn best_candidate(candidates: &[Candidate]) -> Option<(usize, Candidate)> {
    let mut best: Option<(usize, Candidate)> = None;
    for (i, cand) in candidates.iter().enumerate() {
        match &best {
            Some((_, c)) if cand.value > c.value => best = Some((i, cand.clone())),
            Some(_) => {}
            None => best = Some((i, cand.clone())),
        }
    }
    best
}

impl Kana2Kanji {
    #[expect(
        clippy::too_many_arguments,
        reason = "Swift の関数と同じ引数を同じ順で受ける"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "元の関数をそのまま移した（入れ子の制御構造が長い）"
    )]
    pub fn all_zenzai(
        &mut self,
        input_data: &ComposingText,
        zenz: &Zenz,
        zenzai_cache: Option<&ZenzaiCache>,
        zenzai_memoization_cache: &ZenzaiMemoizationCache,
        inference_limit: isize,
        request_rich_candidates: bool,
        personalization_mode: Option<PersonalizationModeTuple<'_>>,
        version_dependent_config: &ZenzaiVersionDependentMode,
        defer_pending_input: bool,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> (LatticeNodeRef, Lattice, ZenzaiCache) {
        let lattice_input_data = Self::zenzai_lattice_input_data(input_data);
        let zenz_input_cursor_position = Self::zenzai_input_cursor_position(input_data);
        let input_style = input_data
            .input()
            .last()
            .map_or(InputStyle::Direct, |element| element.input_style.clone());
        if defer_pending_input
            && personalization_mode.is_none()
            && let Some(zenzai_cache) = zenzai_cache
            && let Some(deferred) =
                self.all_zenzai_for_pending_input(input_data, zenzai_cache, dicdata_store_state)
        {
            return deferred;
        }
        let defers_evaluation_for_pending_input = !request_rich_candidates
            && personalization_mode.is_none()
            && self
                .resolve_predictive_input_source(input_data, &input_style)
                .dropped_suffix_count
                > 0;
        let mut constraint = zenzai_cache.map_or_else(
            || PrefixConstraint::from_bytes(Vec::new()),
            |cache| cache.get_new_constraint(&lattice_input_data),
        );
        let prefix_candidate =
            zenzai_cache.and_then(|cache| cache.prefix_candidate_remaining_in(&lattice_input_data));
        let resolved_conversion_cache_key: Option<ZenzResolvedConversionCacheKey> =
            if !request_rich_candidates
                && personalization_mode.is_none()
                && dicdata_store_state.can_share_static_conversion_results()
            {
                Some(ZenzResolvedConversionCacheKey {
                    input: lattice_input_data.input().to_vec(),
                    convert_target: lattice_input_data.convert_target().to_string(),
                    convert_target_cursor_position: zenz_input_cursor_position,
                    keyboard_language: dicdata_store_state.keyboard_language,
                    version_dependent_config: version_dependent_config.clone(),
                    prefix_constraint: constraint.clone(),
                    inference_limit,
                })
            } else {
                None
            };
        if let Some(key) = &resolved_conversion_cache_key
            && let Some(cached) = zenzai_memoization_cache.cached_resolved_conversion(key)
        {
            let lattice = restored_lattice(&cached.result_lattice_head, &lattice_input_data);
            let eos_node = LatticeNode::eos_node();
            eos_node.lock().prevs.clone_from(&cached.result_prevs);
            let next_cache = if let Some(zenzai_cache) = zenzai_cache {
                zenzai_cache.updating_result(
                    &lattice_input_data,
                    cached.prefix_constraint.clone(),
                    cached.satisfying_candidate.clone(),
                )
            } else {
                ZenzaiCache::new(
                    lattice_input_data.clone(),
                    cached.prefix_constraint.clone(),
                    Some(cached.satisfying_candidate.clone()),
                    Some(cached.satisfying_candidate.clone()),
                    None,
                )
            };
            return (eos_node, lattice, next_cache);
        }
        swift_utils::debug!("initial constraint", format!("{constraint:?}"));
        let eos_node = LatticeNode::eos_node();
        let mut lattice = Lattice::new();
        let mut lattice_is_complete = true;
        let mut constructed_candidates: Vec<(RegisteredNode, Candidate)> = Vec::new();
        let mut inserted_candidates: Vec<(RegisteredNode, Candidate)> = Vec::new();
        let make_cache = |lattice: &Lattice,
                          lattice_is_complete: bool,
                          constraint: PrefixConstraint,
                          satisfying_candidate: Option<Candidate>,
                          evaluated_satisfying_candidate: Option<Candidate>|
         -> ZenzaiCache {
            ZenzaiCache::new_with_lattice(
                lattice_input_data.clone(),
                constraint,
                satisfying_candidate,
                evaluated_satisfying_candidate,
                prefix_candidate.clone(),
                lattice_is_complete.then(|| lattice.clone()),
            )
        };
        let mut inference_limit = inference_limit;
        let mut draft_iteration: usize = 0;
        let mut unconstrained_draft: Option<Candidate> = None;
        let mut restored_since_inference: Vec<Vec<u8>> = Vec::new();
        let mut previous_evaluation_prompt: Option<String> = None;

        let cache: ZenzaiCache = 'search: loop {
            let draft_cache_key: Option<ZenzDraftConversionCacheKey> = if draft_iteration == 0
                && !request_rich_candidates
                && personalization_mode.is_none()
                && dicdata_store_state.can_share_static_conversion_results()
            {
                Some(ZenzDraftConversionCacheKey {
                    input: lattice_input_data.input().to_vec(),
                    convert_target: lattice_input_data.convert_target().to_string(),
                    convert_target_cursor_position: zenz_input_cursor_position,
                    keyboard_language: dicdata_store_state.keyboard_language,
                    version_dependent_config: version_dependent_config.clone(),
                    prefix_constraint: constraint.clone(),
                })
            } else {
                None
            };
            let cached_draft: Option<ZenzDraftConversion> = draft_cache_key
                .as_ref()
                .and_then(|key| zenzai_memoization_cache.cached_draft_conversion(key));
            let preprocessed_lattice: Option<Lattice> = if cached_draft.is_some() {
                None
            } else if !lattice.is_empty() {
                lattice.reset_node_states();
                Some(lattice.clone())
            } else {
                zenzai_cache.and_then(|cache| {
                    cache.get_preprocessed_lattice(&lattice_input_data, self, dicdata_store_state)
                })
            };
            let (draft_result, draft_lattice): (LatticeNodeRef, Lattice) =
                if let Some(cached_draft) = &cached_draft {
                    let cached_lattice =
                        restored_lattice(&cached_draft.result_lattice_head, &lattice_input_data);
                    let cached_result = LatticeNode::eos_node();
                    cached_result
                        .lock()
                        .prevs
                        .clone_from(&cached_draft.result_prevs);
                    lattice_is_complete = false;
                    (cached_result, cached_lattice)
                } else if constraint.is_empty() {
                    self.kana2lattice_all(
                        &lattice_input_data,
                        2,
                        false,
                        preprocessed_lattice,
                        dicdata_store_state,
                    )
                } else {
                    let constrained_n_best = if request_rich_candidates { 3 } else { 1 };
                    self.kana2lattice_all_with_prefix_constraint(
                        &lattice_input_data,
                        constrained_n_best,
                        &constraint,
                        preprocessed_lattice,
                        dicdata_store_state,
                    )
                };
            if let Some(draft_cache_key) = draft_cache_key
                && cached_draft.is_none()
            {
                zenzai_memoization_cache.cache_draft_conversion(
                    ZenzDraftConversion {
                        result_prevs: draft_result.lock().prevs.clone(),
                        result_lattice_head: resolved_lattice_head(&draft_lattice),
                    },
                    draft_cache_key,
                );
            }
            if lattice.is_empty() {
                lattice = draft_lattice;
            }
            let mut draft_prevs: Vec<RegisteredNode> = draft_result.lock().prevs.clone();
            let mut candidates: Vec<Candidate> = draft_result
                .lock()
                .get_candidate_data()
                .iter()
                .map(|data| self.process_clause_candidate(data))
                .collect();
            constructed_candidates
                .extend(draft_prevs.iter().cloned().zip(candidates.iter().cloned()));
            let mut best = best_candidate(&candidates);
            if let Some((index, _)) = &best
                && let Some((node, candidate)) =
                    self.respelled_draft(at_ref(&draft_prevs, *index), &lattice, &constraint)
            {
                best = Some((candidates.len(), candidate.clone()));
                candidates.push(candidate);
                draft_prevs.push(node);
            }
            draft_iteration += 1;
            let Some((mut index, mut candidate)) = best else {
                swift_utils::debug!("best was not found!");
                break 'search make_cache(
                    &lattice,
                    lattice_is_complete,
                    PrefixConstraint::from_bytes(Vec::new()),
                    None,
                    None,
                );
            };

            'review: loop {
                if !lattice_is_complete && candidate.data.iter().any(is_katakana_word) {
                    lattice = Lattice::new();
                    lattice_is_complete = true;
                    continue 'search;
                }
                let may_split_word = candidate
                    .data
                    .split_last()
                    .is_some_and(|(_, rest)| rest.iter().any(can_split_word));
                if may_split_word && unconstrained_draft.is_none() {
                    let (draft_result, _) = self.kana2lattice_all(
                        &lattice_input_data,
                        1,
                        false,
                        None,
                        dicdata_store_state,
                    );
                    let drafts: Vec<Candidate> = draft_result
                        .lock()
                        .get_candidate_data()
                        .iter()
                        .map(|data| self.process_clause_candidate(data))
                        .collect();
                    unconstrained_draft = best_candidate(&drafts).map(|(_, draft)| draft);
                }
                if may_split_word
                    && let Some(draft) = &unconstrained_draft
                    && let Some(kept) = word_split_by_model(draft, &candidate)
                    && constraint.fixed_prefix.is_none_or(|fixed| {
                        constraint
                            .constraint
                            .get(..fixed.byte_count)
                            .is_some_and(|fixed| kept.as_bytes().starts_with(fixed))
                    })
                    && !restored_since_inference
                        .iter()
                        .any(|restored| restored.as_slice() == kept.as_bytes())
                {
                    restored_since_inference.push(kept.as_bytes().to_vec());
                    constraint.constraint = kept.into_bytes();
                    constraint.has_eos = false;
                    if !lattice_is_complete {
                        lattice = Lattice::new();
                        lattice_is_complete = true;
                    }
                    continue 'search;
                }
                inserted_candidates
                    .insert(0, (at_ref(&draft_prevs, index).clone(), candidate.clone()));
                if inference_limit == 0 {
                    swift_utils::debug!(
                        "inference limit!",
                        candidate.text.clone(),
                        "is used for excuse"
                    );
                    break 'search make_cache(
                        &lattice,
                        lattice_is_complete,
                        constraint.clone(),
                        Some(candidate.clone()),
                        None,
                    );
                }
                if defers_evaluation_for_pending_input {
                    let evaluated_candidate = if constraint.is_empty() {
                        None
                    } else {
                        zenzai_cache.and_then(|cache| cache.evaluated_satisfying_candidate.clone())
                    };
                    break 'search make_cache(
                        &lattice,
                        lattice_is_complete,
                        constraint.clone(),
                        evaluated_candidate.clone(),
                        evaluated_candidate,
                    );
                }
                let review_result = zenz.candidate_evaluate(
                    input_data.convert_target(),
                    zenz_input_cursor_position,
                    std::slice::from_ref(&candidate),
                    request_rich_candidates,
                    &constraint,
                    &kept_katakana_words(&candidate, &lattice),
                    personalization_mode,
                    version_dependent_config,
                    zenzai_memoization_cache,
                    &mut previous_evaluation_prompt,
                );
                inference_limit -= 1;
                restored_since_inference.clear();
                let next_action = Self::review(index, &candidates, review_result, &mut constraint);
                match next_action {
                    NextAction::Return {
                        constraint: returned_constraint,
                        alternative_constraints,
                        satisfied,
                    } => {
                        let constraint = returned_constraint;
                        if request_rich_candidates {
                            for alternative_constraint in alternative_constraints
                                .iter()
                                .rev()
                                .filter(|item| item.probability_ratio > 0.25)
                            {
                                let normalized_alternative_constraint =
                                    Self::normalized_zenz_constraint(
                                        &alternative_constraint.prefix_constraint,
                                        false,
                                        false,
                                        None,
                                    );
                                let mut most_likely_candidate: Option<&(
                                    RegisteredNode,
                                    Candidate,
                                )> = None;
                                for item in constructed_candidates.iter().filter(|item| {
                                    Self::candidate_satisfies(
                                        &item.1,
                                        &normalized_alternative_constraint,
                                    )
                                }) {
                                    match most_likely_candidate {
                                        Some(current) if current.1.value < item.1.value => {
                                            most_likely_candidate = Some(item);
                                        }
                                        Some(_) => {}
                                        None => most_likely_candidate = Some(item),
                                    }
                                }
                                if let Some(most_likely_candidate) = most_likely_candidate.cloned()
                                {
                                    let at = 1.min(inserted_candidates.len());
                                    inserted_candidates.insert(at, most_likely_candidate);
                                } else if alternative_constraint.probability_ratio > 0.5 {
                                    lattice.reset_node_states();
                                    let (alt_result, _alt_lattice) = self
                                        .kana2lattice_all_with_prefix_constraint(
                                            &lattice_input_data,
                                            3,
                                            &normalized_alternative_constraint,
                                            Some(lattice.clone()),
                                            dicdata_store_state,
                                        );
                                    let alt_prevs: Vec<RegisteredNode> =
                                        alt_result.lock().prevs.clone();
                                    let alt_candidates: Vec<Candidate> = alt_result
                                        .lock()
                                        .get_candidate_data()
                                        .iter()
                                        .map(|data| self.process_clause_candidate(data))
                                        .collect();
                                    if let Some((alt_index, alt_candidate)) =
                                        best_candidate(&alt_candidates)
                                    {
                                        let at = 1.min(inserted_candidates.len());
                                        inserted_candidates.insert(
                                            at,
                                            (at_ref(&alt_prevs, alt_index).clone(), alt_candidate),
                                        );
                                    }
                                }
                            }
                        }
                        if satisfied {
                            if let Some(key) = &resolved_conversion_cache_key
                                && inserted_candidates
                                    .iter()
                                    .all(|item| item.1.data.iter().all(|data| !is_user_word(data)))
                            {
                                zenzai_memoization_cache.cache_resolved_conversion(
                                    ZenzResolvedConversion {
                                        result_prevs: inserted_candidates
                                            .iter()
                                            .map(|item| item.0.clone())
                                            .collect(),
                                        result_lattice_head: resolved_lattice_head(&lattice),
                                        prefix_constraint: constraint.clone(),
                                        satisfying_candidate: candidate.clone(),
                                    },
                                    key.clone(),
                                );
                            }
                            break 'search make_cache(
                                &lattice,
                                lattice_is_complete,
                                constraint,
                                Some(candidate.clone()),
                                Some(candidate.clone()),
                            );
                        }
                        break 'search make_cache(
                            &lattice,
                            lattice_is_complete,
                            constraint,
                            None,
                            None,
                        );
                    }
                    NextAction::Continue => {
                        if !lattice_is_complete {
                            lattice = Lattice::new();
                            lattice_is_complete = true;
                        }
                        break 'review;
                    }
                    NextAction::Retry(candidate_index) => {
                        index = candidate_index;
                        candidate = at_ref(&candidates, candidate_index).clone();
                    }
                }
            }
        };
        eos_node.lock().prevs = inserted_candidates
            .iter()
            .map(|item| item.0.clone())
            .collect();
        (eos_node, lattice, cache)
    }

    pub fn all_zenzai_for_pending_input(
        &mut self,
        input_data: &ComposingText,
        zenzai_cache: &ZenzaiCache,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Option<(LatticeNodeRef, Lattice, ZenzaiCache)> {
        let lattice_input_data = Self::zenzai_lattice_input_data(input_data);
        let input_style = lattice_input_data
            .input()
            .last()
            .map_or(InputStyle::Direct, |element| element.input_style.clone());
        let dropped_suffix_count = self
            .resolve_predictive_input_source(&lattice_input_data, &input_style)
            .dropped_suffix_count;
        if dropped_suffix_count == 0
            || !zenzai_cache.continues_with_pending_input(&lattice_input_data, dropped_suffix_count)
        {
            return None;
        }
        self.draft_for_pending_input(&lattice_input_data, zenzai_cache, dicdata_store_state)
    }

    fn respelled_draft(
        &mut self,
        draft: &RegisteredNode,
        lattice: &Lattice,
        constraint: &PrefixConstraint,
    ) -> Option<(RegisteredNode, Candidate)> {
        if constraint.ignore_memory_and_user_dictionary {
            return None;
        }
        let node = self.dicdata_store.respell(draft, lattice, constraint)?;
        let candidate = self.process_clause_candidate(&node.get_candidate_data());
        Some((node, candidate))
    }

    fn draft_for_pending_input(
        &mut self,
        lattice_input_data: &ComposingText,
        zenzai_cache: &ZenzaiCache,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Option<(LatticeNodeRef, Lattice, ZenzaiCache)> {
        let constraint = zenzai_cache.get_display_constraint(lattice_input_data);
        let preprocessed_lattice =
            zenzai_cache.get_preprocessed_lattice(lattice_input_data, self, dicdata_store_state);
        let (draft_result, lattice) = if constraint.is_empty() {
            self.kana2lattice_all(
                lattice_input_data,
                1,
                false,
                preprocessed_lattice,
                dicdata_store_state,
            )
        } else {
            self.kana2lattice_all_with_prefix_constraint(
                lattice_input_data,
                1,
                &constraint,
                preprocessed_lattice,
                dicdata_store_state,
            )
        };
        let draft_prevs: Vec<RegisteredNode> = draft_result.lock().prevs.clone();
        let candidates: Vec<Candidate> = draft_result
            .lock()
            .get_candidate_data()
            .iter()
            .map(|data| self.process_clause_candidate(data))
            .collect();
        let (index, _) = best_candidate(&candidates)?;
        let draft = at_ref(&draft_prevs, index);
        let respelled = self.respelled_draft(draft, &lattice, &constraint);
        let eos_node = LatticeNode::eos_node();
        eos_node.lock().prevs = vec![respelled.map_or_else(|| draft.clone(), |(node, _)| node)];
        Some((eos_node, lattice, zenzai_cache.for_pending_input()))
    }

    #[must_use]
    pub fn zenzai_lattice_input_data(input_data: &ComposingText) -> ComposingText {
        if input_data.is_at_end_index() {
            input_data.clone()
        } else {
            input_data.prefix_to_cursor_position()
        }
    }

    #[must_use]
    pub fn zenzai_input_cursor_position(input_data: &ComposingText) -> Option<isize> {
        if input_data.is_at_end_index() {
            None
        } else {
            Some(input_data.convert_target_cursor_position())
        }
    }

    fn review(
        candidate_index: usize,
        candidates: &[Candidate],
        review_result: CandidateEvaluationResult,
        constraint: &mut PrefixConstraint,
    ) -> NextAction {
        match review_result {
            CandidateEvaluationResult::Error => {
                swift_utils::debug!("error");
                NextAction::Return {
                    constraint: constraint.clone(),
                    alternative_constraints: Vec::new(),
                    satisfied: false,
                }
            }
            CandidateEvaluationResult::Pass {
                score,
                alternative_constraints,
            } => {
                swift_utils::debug!("passed:", score);
                NextAction::Return {
                    constraint: constraint.clone(),
                    alternative_constraints,
                    satisfied: true,
                }
            }
            CandidateEvaluationResult::FixRequired { prefix_constraint } => {
                let new_constraint = Self::normalized_zenz_constraint(
                    &prefix_constraint,
                    false,
                    constraint.ignore_memory_and_user_dictionary,
                    constraint.fixed_prefix,
                );
                Self::review_new_constraint(
                    candidate_index,
                    candidates,
                    constraint,
                    new_constraint,
                    "fixRequired",
                )
            }
            CandidateEvaluationResult::WholeResult(whole_constraint) => {
                let new_constraint = Self::normalized_zenz_constraint(
                    whole_constraint.as_bytes(),
                    true,
                    constraint.ignore_memory_and_user_dictionary,
                    constraint.fixed_prefix,
                );
                Self::review_new_constraint(
                    candidate_index,
                    candidates,
                    constraint,
                    new_constraint,
                    "wholeResult",
                )
            }
        }
    }

    fn review_new_constraint(
        candidate_index: usize,
        candidates: &[Candidate],
        constraint: &mut PrefixConstraint,
        new_constraint: PrefixConstraint,
        kind: &str,
    ) -> NextAction {
        if *constraint == new_constraint {
            if !constraint.ignore_memory_and_user_dictionary
                && at_ref(candidates, candidate_index)
                    .data
                    .iter()
                    .any(is_user_word)
            {
                swift_utils::debug!(
                    "same constraint (",
                    kind,
                    "), but retry without memory and user dictionary:",
                    format!("{new_constraint:?}")
                );
                constraint.ignore_memory_and_user_dictionary = true;
                return Self::retry_candidate(candidate_index, candidates, &new_constraint)
                    .map_or(NextAction::Continue, NextAction::Retry);
            }
            swift_utils::debug!(
                "same constraint (",
                kind,
                "):",
                format!("{new_constraint:?}")
            );
            return NextAction::Return {
                constraint: PrefixConstraint::from_bytes(Vec::new()),
                alternative_constraints: Vec::new(),
                satisfied: false,
            };
        }
        let is_incremental_update = new_constraint
            .constraint
            .starts_with(&constraint.constraint);
        *constraint = new_constraint.clone();
        swift_utils::debug!("update constraint:", format!("{constraint:?}"));
        if is_incremental_update
            && let Some(i) = Self::retry_candidate(candidate_index, candidates, &new_constraint)
        {
            return NextAction::Retry(i);
        }
        NextAction::Continue
    }

    fn retry_candidate(
        candidate_index: usize,
        candidates: &[Candidate],
        constraint: &PrefixConstraint,
    ) -> Option<usize> {
        let mut best: Option<(usize, &Candidate)> = None;
        for (i, candidate) in candidates.iter().enumerate() {
            if i != candidate_index
                && Self::candidate_satisfies(candidate, constraint)
                && Self::heuristic_retry_validation(&candidate.text)
                && best.is_none_or(|(_, best)| best.value < candidate.value)
            {
                best = Some((i, candidate));
            }
        }
        let (i, candidate) = best?;
        swift_utils::debug!("found", candidate.text.clone(), "as another retry");
        Some(i)
    }

    #[must_use]
    pub fn normalized_zenz_constraint(
        constraint_bytes: &[u8],
        default_has_eos: bool,
        ignore_memory_and_user_dictionary: bool,
        fixed_prefix: Option<FixedPrefix>,
    ) -> PrefixConstraint {
        if let Some(prefix) = Self::prefix_before_alignment_separator(constraint_bytes) {
            return PrefixConstraint::new(
                prefix,
                true,
                ignore_memory_and_user_dictionary,
                fixed_prefix,
            );
        }
        PrefixConstraint::new(
            constraint_bytes.to_vec(),
            default_has_eos,
            ignore_memory_and_user_dictionary,
            fixed_prefix,
        )
    }

    fn prefix_before_alignment_separator(bytes: &[u8]) -> Option<Vec<u8>> {
        let separator = ZenzPromptBuilder::ALIGNMENT_SEPARATOR.as_bytes();
        if bytes.len() < separator.len() {
            return None;
        }
        for index in 0..=(bytes.len() - separator.len()) {
            let window = unwrap_or_trap(bytes.get(index..index + separator.len()));
            if window == separator {
                return Some(unwrap_or_trap(bytes.get(..index)).to_vec());
            }
        }
        None
    }

    fn candidate_satisfies(candidate: &Candidate, constraint: &PrefixConstraint) -> bool {
        if constraint.has_eos {
            candidate.text.as_bytes() == constraint.constraint.as_slice()
        } else {
            candidate
                .text
                .as_bytes()
                .starts_with(&constraint.constraint)
        }
    }

    fn heuristic_retry_validation(text: &str) -> bool {
        !text.chars().any(|c| c == '\u{3099}' || c == '\u{309A}')
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input_management::composing_text::ComposingCount;

    fn candidate(text: &str, value: f32) -> Candidate {
        Candidate::simple(text, value, ComposingCount::InputCount(1), 0, Vec::new())
    }

    #[test]
    fn a_rejected_candidate_is_replaced_by_the_best_one() {
        let constraint = PrefixConstraint::new("塞".as_bytes().to_vec(), false, false, None);
        let mut candidates = vec![
            candidate("塞井で", -30.0),
            candidate("負債で", -5.0),
            candidate("塞いで", -12.0),
            candidate("塞いデ", -12.0),
            candidate("塞か\u{3099}で", -1.0),
        ];
        assert_eq!(
            Kana2Kanji::retry_candidate(1, &candidates, &constraint),
            Some(2)
        );
        assert_eq!(
            Kana2Kanji::retry_candidate(2, &candidates, &constraint),
            Some(3)
        );
        candidates.truncate(2);
        assert_eq!(
            Kana2Kanji::retry_candidate(0, &candidates, &constraint),
            None
        );
    }
}
