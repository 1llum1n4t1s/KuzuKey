use std::collections::HashSet;
use std::sync::Arc;

use swift_utils::array_utils::suffix_while;
use swift_utils::{Character, StringUtils, characters};

use super::convert_request_options::{ConvertRequestOptions, RequestQuery, TypoCorrectionMode};
use super::converter_behavior_semantics::ReplacementTarget;
use super::kana_kanji_converter::KanaKanjiConverter;
use super::keyboard_language::KeyboardLanguage;
use super::util::{
    count_of, element, has_prefix_string, max_by_less, min_count, same_string, slice_or_trap,
    sort_by_less, to_index, to_isize, unwrap_or_trap,
};
use super::{Candidate, CandidateData, ConversionResult};
use crate::PValue;
use crate::conversion_algorithms::lattice::{DualIndex, Lattice};
use crate::conversion_algorithms::lattice_node::LatticeNodeRef;
use crate::conversion_algorithms::post_composition_prediction_candidate::{
    PostCompositionPredictionCandidate, PredictionType,
};
use crate::conversion_algorithms::prediction::is_roman_character;
use crate::conversion_algorithms::zenzai::sentence_model::Preparation;
use crate::dictionary_management::dicdata_store::DicdataStore;
use crate::dictionary_management::entry::{CIDData, DicdataElement, MIDData};
use crate::dictionary_management::learning_memory::LearningConfig;
use crate::input_management::{
    ComposingCount, ComposingText, InputStyle, InputStyleManager, InputTableID,
};

fn less_by_ruby_count_then_value(a: &Candidate, b: &Candidate) -> bool {
    if a.ruby_count == b.ruby_count {
        a.value > b.value
    } else {
        a.ruby_count > b.ruby_count
    }
}

impl KanaKanjiConverter {
    pub(super) fn update_if_required(&mut self, options: &ConvertRequestOptions) {
        self.dicdata_store_state
            .update_weak_one_off_katakana(options.weak_one_off_katakana);
        self.dicdata_store_state.learning_memory_manager.ignored = options.ignore_learning_memory;
        self.dicdata_store_state
            .update_keyboard_language(options.keyboard_language);
        self.dicdata_store_state
            .update_user_dictionary_url(&options.shared_container_url, false);
        self.dicdata_store_state
            .update_learning_config(LearningConfig {
                learning_type: options.learning_type,
                max_memory_count: options.max_memory_count,
                memory_url: Some(options.memory_directory_url.clone()),
            });
    }

    #[expect(clippy::too_many_lines, reason = "Swift の processResult と同じ構成")]
    fn process_result(
        &mut self,
        input_data: &ComposingText,
        result: (LatticeNodeRef, Lattice),
        options: &ConvertRequestOptions,
    ) -> ConversionResult {
        let lattice = result.1.clone();
        self.update_current_session_state(|state| {
            state.previous_input_data = Some(input_data.clone());
            state.lattice = lattice;
        });
        let input_style = input_data
            .input()
            .last()
            .map_or(InputStyle::Direct, |element| element.input_style.clone());
        let prefix_candidate: Option<Candidate> = if options.zenzai_mode.enabled {
            self.current_session_state()
                .and_then(|state| state.zenzai_cache.as_ref())
                .and_then(|cache| cache.prefix_candidate.clone())
        } else {
            None
        };
        let prefix_text: Option<String> = prefix_candidate.as_ref().map(Self::prefix_text_of);
        let prefix_text_ref = prefix_text.as_deref();
        let clause_result: Vec<CandidateData> = result.0.lock().get_candidate_data();
        if clause_result.is_empty() {
            self.invalidate_stable_prediction_candidate_cache();
            let candidates = Self::candidates_matching_prefix(
                Self::get_unique_candidate(
                    Self::get_additional_candidate(input_data, options),
                    &HashSet::new(),
                ),
                prefix_text_ref,
            );
            return ConversionResult::new(candidates.clone(), Vec::new(), Vec::new(), candidates);
        }

        let mut best_candidate_data_for_prediction: Option<CandidateData> = None;
        let whole_sentence_unique_candidates: Vec<Candidate>;
        if options.require_japanese_prediction.is_enabled() {
            let clause_result_candidates: Vec<Candidate> = clause_result
                .iter()
                .map(|data| self.converter.process_clause_candidate(data))
                .collect();
            let candidate_pairs: Vec<(&CandidateData, &Candidate)> = clause_result
                .iter()
                .zip(clause_result_candidates.iter())
                .collect();
            let prefix_pairs: Vec<(&CandidateData, &Candidate)> = prefix_text_ref
                .map(|text| {
                    candidate_pairs
                        .iter()
                        .filter(|pair| has_prefix_string(&pair.1.text, text))
                        .copied()
                        .collect()
                })
                .unwrap_or_default();
            let target = if prefix_pairs.is_empty() {
                &candidate_pairs
            } else {
                &prefix_pairs
            };
            best_candidate_data_for_prediction = Some(
                unwrap_or_trap(max_by_less(target.iter().copied(), |a, b| {
                    a.1.value < b.1.value
                }))
                .0
                .clone(),
            );
            whole_sentence_unique_candidates =
                Self::get_unique_candidate(clause_result_candidates, &HashSet::new());
        } else {
            whole_sentence_unique_candidates = Self::get_unique_candidate(
                clause_result
                    .iter()
                    .map(|data| self.converter.process_clause_candidate(data))
                    .collect::<Vec<_>>(),
                &HashSet::new(),
            );
        }
        let user_shortcuts_candidates: Vec<Candidate> = {
            let ruby = input_data.convert_target().to_katakana();
            if ruby.is_empty() {
                Vec::new()
            } else {
                let dicdata = self
                    .converter
                    .dicdata_store
                    .get_perfect_matched_user_shortcuts_dicdata(
                        &ruby,
                        &mut self.dicdata_store_state,
                    );
                let composing_count =
                    ComposingCount::SurfaceCount(to_isize(count_of(input_data.convert_target())));
                dicdata
                    .into_iter()
                    .map(|data| {
                        Candidate::new(
                            data.word.clone(),
                            data.value(),
                            composing_count.clone(),
                            data.mid,
                            vec![data],
                            true,
                            false,
                        )
                    })
                    .collect()
            }
        };

        if options.request_query == RequestQuery::PerfectMatch {
            self.invalidate_stable_prediction_candidate_cache();
            let mut merged = Self::candidates_matching_prefix(
                Self::get_unique_candidate(
                    whole_sentence_unique_candidates
                        .iter()
                        .cloned()
                        .chain(user_shortcuts_candidates),
                    &HashSet::new(),
                ),
                prefix_text_ref,
            );
            if options.zenzai_mode.enabled {
                return ConversionResult::new(merged, Vec::new(), Vec::new(), Vec::new());
            }
            sort_by_less(&mut merged, |a, b| a.value > b.value);
            return ConversionResult::new(merged, Vec::new(), Vec::new(), Vec::new());
        }
        let best_five_sentence_candidates: Vec<Candidate> = if options.zenzai_mode.enabled {
            let mut first5: Vec<Candidate> = whole_sentence_unique_candidates
                .iter()
                .take(5)
                .cloned()
                .collect();
            let mut values: Vec<f32> = first5.iter().map(|c| c.value).collect();
            sort_by_less(&mut values, |a, b| a > b);
            for (item, value) in first5.iter_mut().zip(values) {
                item.value = value;
            }
            first5
        } else {
            min_count(
                whole_sentence_unique_candidates.iter().cloned(),
                5,
                |a, b| a.value > b.value,
            )
        };

        let mut prediction_results: Vec<Candidate> = Vec::new();
        let mut english_prediction_results: Vec<Candidate> = Vec::new();
        let full_candidates: Vec<Candidate>;
        {
            let best_three_prediction_candidates: Vec<Candidate>;
            let mut stable_prediction_candidates: Vec<Candidate> = Vec::new();
            if options.require_japanese_prediction.is_enabled()
                && let Some(best_candidate_data) = best_candidate_data_for_prediction
            {
                let mut predictions = self.get_prediction_candidate(
                    best_candidate_data,
                    input_data,
                    options,
                    prefix_text_ref,
                );
                self.converter.dicdata_store.prefer_just_learned(
                    &mut predictions,
                    &input_data.convert_target().to_katakana(),
                    best_five_sentence_candidates
                        .iter()
                        .map(|candidate| candidate.value)
                        .fold(PValue::NEG_INFINITY, PValue::max),
                );
                let candidates = min_count(
                    Self::get_unique_candidate(predictions, &HashSet::new()),
                    3,
                    |a, b| a.value > b.value,
                );
                let stable = self.stable_prediction_candidates(input_data, &input_style);
                stable_prediction_candidates =
                    Self::candidates_matching_prefix(stable, prefix_text_ref);
                prediction_results =
                    Self::merge_stable_candidates(&stable_prediction_candidates, &candidates, 3);
                if options.require_japanese_prediction.should_mix() {
                    best_three_prediction_candidates = prediction_results.clone();
                } else {
                    best_three_prediction_candidates = Vec::new();
                }
            } else {
                self.invalidate_stable_prediction_candidate_cache();
                best_three_prediction_candidates = Vec::new();
            }
            let mut foreign_candidates: Vec<Candidate> = Vec::new();
            if options.require_english_prediction.is_enabled() {
                let mut english_candidates: Vec<Candidate> = Vec::new();
                english_candidates
                    .extend(self.get_foreign_prediction_candidate(input_data, "en-US", -5.0));
                if options.keyboard_language == KeyboardLanguage::ElGR {
                    english_candidates
                        .extend(self.get_foreign_prediction_candidate(input_data, "el", -5.0));
                }
                english_prediction_results = english_candidates.clone();
                if options.require_english_prediction.should_mix() {
                    foreign_candidates.extend(english_candidates);
                }
            }
            let top_level_additional_candidates =
                self.get_top_level_additional_candidate(input_data, options);
            let mixed_candidates = Self::candidates_matching_prefix(
                Self::get_unique_candidate(
                    best_five_sentence_candidates
                        .iter()
                        .cloned()
                        .chain(best_three_prediction_candidates)
                        .chain(foreign_candidates)
                        .chain(top_level_additional_candidates)
                        .chain(user_shortcuts_candidates),
                    &HashSet::new(),
                ),
                prefix_text_ref,
            );
            if options.require_japanese_prediction.should_mix() {
                full_candidates = Self::merge_stable_candidates(
                    &stable_prediction_candidates,
                    &mixed_candidates,
                    5,
                );
            } else {
                full_candidates = min_count(mixed_candidates, 5, |a, b| a.value > b.value);
            }
        }
        let unique_first_clause_candidates = Self::candidates_matching_prefix(
            Self::get_unique_candidate(
                clause_result
                    .iter()
                    .map(|candidate_data| {
                        let first = unwrap_or_trap(candidate_data.clauses.first());
                        let count = first.0.data_end_index.max(0);
                        let composing_count = first
                            .0
                            .ranges
                            .iter()
                            .fold(ComposingCount::InputCount(0), |acc, range| {
                                ComposingCount::composite(acc, range.count())
                            });
                        Candidate::simple(
                            first.0.text.clone(),
                            first.1,
                            composing_count,
                            first.0.mid,
                            slice_or_trap(&candidate_data.data, 0, to_index(count) + 1).to_vec(),
                        )
                    })
                    .collect::<Vec<_>>(),
                &HashSet::new(),
            ),
            prefix_text_ref,
        );

        let mut first_clause_results = min_count(
            unique_first_clause_candidates.iter().cloned(),
            5,
            less_by_ruby_count_then_value,
        );
        let mut seen_candidate: HashSet<String> =
            Self::text_set(full_candidates.iter().map(|c| c.text.as_str()));
        let first_clause_candidates = min_count(
            Self::get_unique_candidate(unique_first_clause_candidates, &seen_candidate),
            5,
            less_by_ruby_count_then_value,
        );
        for c in &first_clause_candidates {
            seen_candidate.insert(super::util::key_of(&c.text));
        }
        let word_candidates: Vec<Candidate> = {
            let dic_candidates: Vec<Candidate> = result
                .1
                .at(DualIndex::BothIndex {
                    input_index: 0,
                    surface_index: 0,
                })
                .iter()
                .map(|node| {
                    let node = node.lock();
                    Candidate::simple(
                        node.data.word.clone(),
                        node.data.value(),
                        node.range.count(),
                        node.data.mid,
                        vec![node.data.clone()],
                    )
                })
                .collect();
            let additional_candidates = Self::get_additional_candidate(input_data, options);
            let mut candidates = Self::candidates_matching_prefix(
                Self::get_unique_candidate(
                    dic_candidates.into_iter().chain(additional_candidates),
                    &seen_candidate,
                ),
                prefix_text_ref,
            );
            sort_by_less(&mut candidates, |a, b| {
                let count0 = a.ruby_count;
                let count1 = b.ruby_count;
                if count0 == count1 {
                    a.value > b.value
                } else {
                    count0 > count1
                }
            });
            for c in &candidates {
                seen_candidate.insert(super::util::key_of(&c.text));
            }
            let wise_candidates = Self::candidates_matching_prefix(
                Self::get_unique_candidate(
                    self.get_special_candidate(input_data, options),
                    &seen_candidate,
                ),
                prefix_text_ref,
            );
            let at = candidates.len().min(5);
            let tail = candidates.split_off(at);
            candidates.extend(wise_candidates);
            candidates.extend(tail);
            candidates
        };

        self.update_stable_prediction_candidate_cache(
            input_data,
            &input_style,
            &prediction_results,
        );

        let mut result_candidates = full_candidates;
        let target_ruby = input_data.convert_target().to_katakana();
        let check_ruby = |candidate: &Candidate| -> bool {
            same_string(&Self::ruby_of_data(&candidate.data), &target_ruby)
        };
        if !result_candidates.iter().take(3).any(check_ruby) {
            if let Some(candidate_index) = result_candidates
                .iter()
                .enumerate()
                .skip(3)
                .find(|(_, candidate)| check_ruby(candidate))
                .map(|(index, _)| index)
            {
                let candidate = result_candidates.remove(candidate_index);
                let at = result_candidates.len().min(2);
                result_candidates.insert(at, candidate);
            } else if let Some(candidate) = best_five_sentence_candidates
                .iter()
                .find(|candidate| check_ruby(candidate))
            {
                let at = result_candidates.len().min(2);
                result_candidates.insert(at, candidate.clone());
            } else if let Some(candidate) = whole_sentence_unique_candidates
                .iter()
                .find(|candidate| check_ruby(candidate))
            {
                let at = result_candidates.len().min(2);
                result_candidates.insert(at, candidate.clone());
            }
        }

        result_candidates.extend(first_clause_candidates);
        result_candidates.extend(word_candidates);

        let mut result_candidates =
            Self::candidates_matching_prefix(result_candidates, prefix_text_ref);
        prediction_results = Self::candidates_matching_prefix(prediction_results, prefix_text_ref);

        for item in &mut result_candidates {
            self.prepare_candidate_for_result(item, prefix_candidate.as_ref());
        }
        for item in &mut first_clause_results {
            self.prepare_candidate_for_result(item, prefix_candidate.as_ref());
        }
        for item in &mut prediction_results {
            self.prepare_candidate_for_result(item, prefix_candidate.as_ref());
        }
        for item in &mut english_prediction_results {
            item.with_actions(self.get_appropriate_actions(item));
            item.parse_template();
        }
        ConversionResult::new(
            result_candidates,
            prediction_results,
            english_prediction_results,
            first_clause_results,
        )
    }

    fn convert_to_lattice(
        &mut self,
        input_data: &ComposingText,
        n_best: usize,
        zenzai_mode: &super::convert_request_options::ZenzaiMode,
        need_typo_correction: bool,
        meanwhile: Option<&mut dyn FnMut(&mut Self)>,
    ) -> Option<((LatticeNodeRef, Lattice), bool)> {
        if input_data.convert_target().is_empty() {
            return None;
        }

        if zenzai_mode.enabled
            && let Some(model) = &zenzai_mode.sentence_model
        {
            let read_failures = crate::file_system::read_failures();
            let zenzai_cache = self
                .current_session_state()
                .and_then(|state| state.zenzai_cache.clone());
            let preparation = self.converter.prepare_sentence_model(
                input_data,
                zenzai_cache.as_ref(),
                zenzai_mode,
                &mut self.dicdata_store_state,
            );
            let converted = match preparation {
                Some(Preparation::Deferred(deferred)) => Some(*deferred),
                Some(Preparation::Ready(prepared)) => {
                    let all_files_read = !self.converter.dicdata_store.awaits_startup_files()
                        && read_failures == crate::file_system::read_failures();
                    let sentences = match meanwhile.filter(|_| all_files_read) {
                        Some(meanwhile) => prepared.convert_beside(model, || meanwhile(self)),
                        None => prepared.convert(model),
                    };
                    self.converter.finish_sentence_model(
                        *prepared,
                        sentences,
                        &mut self.dicdata_store_state,
                    )
                }
                None => None,
            };
            if let Some((result, nodes, cache)) = converted {
                self.update_current_session_state(|state| {
                    state.previous_input_data = Some(input_data.clone());
                    state.zenzai_cache = Some(cache);
                });
                return Some(((result, nodes), true));
            }
            self.update_current_session_state(|state| {
                state.previous_input_data = None;
                state.completed_data = None;
            });
        } else if zenzai_mode.enabled
            && let Some(model) = self.get_model(&zenzai_mode.weight_url)
        {
            let personalization =
                self.get_zenzai_personalization(zenzai_mode.personalization_mode.as_ref());
            let zenzai_cache = self
                .current_session_state()
                .and_then(|state| state.zenzai_cache.clone());
            let (result, nodes, cache) = self.converter.all_zenzai(
                input_data,
                &model,
                zenzai_cache.as_ref(),
                &self.zenzai_memoization_cache,
                zenzai_mode.inference_limit,
                zenzai_mode.request_rich_candidates,
                personalization
                    .as_ref()
                    .map(|(mode, base, personal)| (mode, base, personal)),
                &zenzai_mode.version_dependent_mode,
                zenzai_mode.defer_pending_input,
                &mut self.dicdata_store_state,
            );
            self.update_current_session_state(|state| {
                state.previous_input_data = Some(input_data.clone());
                state.zenzai_cache = Some(cache);
            });
            return Some(((result, nodes), true));
        } else if self
            .current_session_state()
            .is_some_and(|state| state.zenzai_cache.is_some())
        {
            self.update_current_session_state(|state| {
                state.previous_input_data = None;
                state.completed_data = None;
                state.zenzai_cache = None;
            });
        }

        let Some(previous_input_data) = self
            .current_session_state()
            .and_then(|state| state.previous_input_data.clone())
        else {
            swift_utils::debug!("convertToLattice: 新規計算用の関数を呼びますA");
            let result = self
                .take_searched(input_data, n_best, need_typo_correction)
                .unwrap_or_else(|| {
                    self.converter.kana2lattice_all(
                        input_data,
                        n_best,
                        need_typo_correction,
                        None,
                        &mut self.dicdata_store_state,
                    )
                });
            self.update_current_session_state(|state| {
                state.previous_input_data = Some(input_data.clone());
            });
            return Some((result, false));
        };

        let lattice = self
            .current_session_state()
            .map(|state| state.lattice.clone())
            .unwrap_or_default();

        if previous_input_data == *input_data {
            let result = self
                .converter
                .kana2lattice_no_change(n_best, (&previous_input_data, &lattice));
            self.update_current_session_state(|state| {
                state.previous_input_data = Some(input_data.clone());
            });
            return Some((result, false));
        }

        let completed_data = self
            .current_session_state()
            .and_then(|state| state.completed_data.clone());
        if let Some(completed_data) = completed_data
            && previous_input_data.input_has_suffix(input_data)
        {
            let result = self.converter.kana2lattice_after_complete(
                input_data,
                &completed_data,
                n_best,
                (&previous_input_data, &lattice),
                need_typo_correction,
            );
            self.update_current_session_state(|state| {
                state.previous_input_data = Some(input_data.clone());
                state.completed_data = None;
            });
            return Some((result, false));
        }

        let diff = input_data.difference_suffix(&previous_input_data);

        let result = self.converter.kana2lattice_changed(
            input_data,
            n_best,
            diff,
            (&previous_input_data, &lattice),
            need_typo_correction,
            &mut self.dicdata_store_state,
        );
        self.update_current_session_state(|state| {
            state.previous_input_data = Some(input_data.clone());
        });

        Some((result, false))
    }

    pub fn request_word_predictions(
        &mut self,
        input_data: &ComposingText,
        options: &ConvertRequestOptions,
        limit: usize,
    ) -> Vec<Candidate> {
        if input_data.convert_target().is_empty() {
            return Vec::new();
        }
        self.update_if_required(options);
        self.reread_startup_files();
        let _reads = crate::file_system::ConversionReads::begin();
        let (keys, include_exact) = Self::word_prediction_keys(input_data);
        let mut words = Vec::new();
        for key in &keys {
            words.extend(self.converter.dicdata_store.get_word_predictions(
                key,
                &mut self.dicdata_store_state,
                include_exact,
                limit,
            ));
        }
        words.sort_by(|(a, left), (b, right)| {
            b.total_cmp(a)
                .then_with(|| left.ruby.cmp(&right.ruby))
                .then_with(|| left.word.cmp(&right.word))
        });
        let mut seen = HashSet::new();
        words.retain(|(_, element)| seen.insert(element.word.clone()));
        words.truncate(limit);
        let count = ComposingCount::InputCount(to_isize(input_data.input().len()));
        words
            .into_iter()
            .map(|(value, element)| {
                Candidate::new(
                    element.word.clone(),
                    value,
                    count.clone(),
                    element.mid,
                    vec![element],
                    true,
                    true,
                )
            })
            .collect()
    }

    fn word_prediction_keys(input_data: &ComposingText) -> (Vec<String>, bool) {
        let reading = input_data.convert_target().to_katakana();
        let style = input_data
            .input()
            .last()
            .map_or(InputStyle::Direct, |element| element.input_style.clone());
        let table = match &style {
            InputStyle::Direct => return (vec![reading], false),
            InputStyle::Roman2Kana => {
                InputStyleManager::shared().table(&InputTableID::DefaultRomanToKana)
            }
            InputStyle::Mapped(id) => InputStyleManager::shared().table(id),
        };
        let reading_characters = characters(&reading);
        let roman = suffix_while(&reading_characters, is_roman_character);
        if roman.is_empty() {
            return (vec![reading], false);
        }
        let prefix: String = reading_characters
            .iter()
            .take(reading_characters.len() - roman.len())
            .map(Character::as_str)
            .collect();
        if prefix.is_empty() {
            return (Vec::new(), true);
        }
        let roman: String = roman.iter().map(Character::as_str).collect();
        let keys = table
            .possible_nexts(&roman)
            .unwrap_or_default()
            .iter()
            .map(|next| format!("{prefix}{}", next.to_katakana()))
            .collect();
        (keys, true)
    }

    pub fn request_candidates(
        &mut self,
        input_data: &ComposingText,
        options: &ConvertRequestOptions,
    ) -> ConversionResult {
        self.request_candidates_beside(input_data, options, None)
    }

    pub fn request_candidates_beside(
        &mut self,
        input_data: &ComposingText,
        options: &ConvertRequestOptions,
        meanwhile: Option<&mut dyn FnMut(&mut Self)>,
    ) -> ConversionResult {
        swift_utils::debug!("requestCandidates");
        if input_data.convert_target().is_empty() {
            return Self::empty_result();
        }
        if options.should_reset_memory
            && let Err(error) = self.reset_memory()
        {
            swift_utils::debug!("LearningManager reset failed", error);
        }
        self.update_if_required(options);
        self.reread_startup_files();
        let _reads = crate::file_system::ConversionReads::begin();
        let need_typo_correction = Self::is_classic_typo_correction_enabled(options);
        let read_failures = crate::file_system::read_failures();

        let left_words: &[DicdataElement] = if options.zenzai_mode.enabled {
            &[]
        } else {
            &options.left_words
        };
        self.converter
            .dicdata_store
            .set_left(left_words, &mut self.dicdata_store_state);
        self.discard_result_for_other_left();
        let result = self
            .convert_to_lattice(
                input_data,
                options.n_best,
                &options.zenzai_mode,
                need_typo_correction,
                meanwhile,
            )
            .map_or_else(Self::empty_result, |(result, used_zenzai)| {
                if !used_zenzai {
                    self.converter.add_respelled(&result.0, &result.1);
                }
                self.process_result(input_data, result, options)
            });
        self.converter.dicdata_store.clear_left();
        if read_failures != crate::file_system::read_failures() {
            self.discard_cached_conversions();
        }
        result
    }

    fn discard_result_for_other_left(&mut self) {
        let left = self.converter.dicdata_store.left();
        self.update_current_session_state(|state| {
            let same = match (&state.left, &left) {
                (Some(old), Some(new)) => Arc::ptr_eq(old, new),
                (None, None) => true,
                _ => false,
            };
            if !same {
                let same_words = match (&state.left, &left) {
                    (Some(old), Some(new)) => old.follows_same_words(new),
                    _ => false,
                };
                if !same_words {
                    state.stable_prediction_candidate_cache = None;
                }
                state.left = left;
                state.previous_input_data = None;
                state.lattice = Lattice::default();
                state.completed_data = None;
            }
        });
    }

    pub(super) fn is_classic_typo_correction_enabled(options: &ConvertRequestOptions) -> bool {
        match options.typo_correction_mode {
            TypoCorrectionMode::Enabled => true,
            TypoCorrectionMode::Disabled | TypoCorrectionMode::Automatic => false,
        }
    }

    pub fn request_post_composition_prediction_candidates(
        &mut self,
        left_side_candidate: &Candidate,
        options: &ConvertRequestOptions,
    ) -> Vec<PostCompositionPredictionCandidate> {
        self.reread_startup_files();
        let _reads = crate::file_system::ConversionReads::begin();
        let mut zero_hint_results = Self::get_unique_post_composition_prediction_candidate(
            self.converter
                .get_zero_hint_prediction_candidates(std::slice::from_ref(left_side_candidate), 15),
            &HashSet::new(),
        );
        {
            let mut joshi_count = 0;
            let mut results: Vec<PostCompositionPredictionCandidate> = Vec::new();
            for candidate in zero_hint_results {
                match &candidate.prediction_type {
                    PredictionType::Additional { data } => {
                        let rcid = data.last().map_or(CIDData::Eos.cid(), |last| last.rcid);
                        if CIDData::is_joshi(rcid) {
                            if joshi_count < 3 {
                                results.push(candidate);
                                joshi_count += 1;
                            }
                        } else {
                            results.push(candidate);
                        }
                    }
                    PredictionType::Replacement { .. } => results.push(candidate),
                }
            }
            zero_hint_results = results;
        }

        let prediction_results = self.converter.get_post_composition_prediction_candidates(
            left_side_candidate,
            15,
            &mut self.dicdata_store_state,
        );
        let replacer = &options.text_replacer;
        let mut emoji_candidates: Vec<PostCompositionPredictionCandidate> = Vec::new();
        for data in &left_side_candidate.data {
            if !DicdataStore::include_mm_value_calculation(data) {
                continue;
            }
            let result = replacer.get_search_result(&data.word, &[ReplacementTarget::Emoji], true);
            for emoji in result {
                emoji_candidates.push(PostCompositionPredictionCandidate::new(
                    emoji.text.clone(),
                    -3.0,
                    PredictionType::Additional {
                        data: vec![element(
                            emoji.text.as_str(),
                            "エモジ",
                            CIDData::記号.cid(),
                            MIDData::一般.mid(),
                            -3.0,
                        )],
                    },
                ));
            }
        }
        let emoji_candidates = Self::get_unique_post_composition_prediction_candidate(
            emoji_candidates,
            &HashSet::new(),
        );

        let mut results: Vec<PostCompositionPredictionCandidate> = Vec::new();
        let mut seen_candidates: HashSet<String> = HashSet::new();

        let last_emojis: Vec<PostCompositionPredictionCandidate> = emoji_candidates
            .iter()
            .skip(emoji_candidates.len().saturating_sub(3))
            .cloned()
            .collect();
        results.extend(last_emojis.iter().cloned());
        for c in &last_emojis {
            seen_candidates.insert(super::util::key_of(&c.text));
        }
        let results_count = to_isize(results.len());
        let predictions_count =
            ((10 - results_count) / 2).max(10 - results_count - to_isize(zero_hint_results.len()));
        let predictions = min_count(
            Self::get_unique_post_composition_prediction_candidate(
                prediction_results,
                &seen_candidates,
            ),
            predictions_count,
            |a, b| a.value > b.value,
        );
        results.extend(predictions.iter().cloned());
        for c in &predictions {
            seen_candidates.insert(super::util::key_of(&c.text));
        }

        let zero_hints = Self::get_unique_post_composition_prediction_candidate(
            zero_hint_results,
            &seen_candidates,
        );
        let remaining = 10 - to_isize(results.len());
        results.extend(min_count(zero_hints, remaining, |a, b| a.value > b.value));
        results
    }
}
