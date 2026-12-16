//! `ConverterAPI/KanaKanjiConverter.swift` の候補を作る関数（重複除去・英語・予測・付加的な候補）

use std::collections::{HashMap, HashSet};

use swift_utils::character::swift_uppercased;
use swift_utils::{Character, StringUtils, characters, nfc};

use super::convert_request_options::{
    ConvertRequestOptions, PredictionMode, ZenzaiVersionDependentMode,
};
use super::kana_kanji_converter::KanaKanjiConverter;
use super::util::{
    count_of, element, element_from_ruby, has_prefix_string, key_of, same_string, sorted_by_less,
    unwrap_or_trap,
};
use super::{Candidate, CandidateData, ClauseDataUnit};
use crate::PValue;
use crate::conversion_algorithms::post_composition_prediction_candidate::PostCompositionPredictionCandidate;
use crate::dictionary_management::entry::{CIDData, DicdataElement, MIDData};
use crate::input_management::{ComposingCount, ComposingText, InputPiece, InputStyle};

/// `String` の `<`（正規化した上でのコードポイント順）
fn string_less(a: &str, b: &str) -> bool {
    nfc(a) < nfc(b)
}

fn ruby_of_characters(input_data: &ComposingText) -> String {
    input_data
        .input()
        .iter()
        .filter_map(|element| match &element.piece {
            InputPiece::Character(character) => Some(character.as_str()),
            _ => None,
        })
        .collect()
}

/// `Character.isASCII`
pub(crate) fn is_ascii_character(character: &Character) -> bool {
    let text = character.as_str();
    text == "\r\n" || (text.len() == 1 && text.is_ascii())
}

impl KanaKanjiConverter {
    /// `getSpecialCandidate(_:options:)`: 賢い変換候補を生成する関数。
    pub(crate) fn get_special_candidate(
        &self,
        input_data: &ComposingText,
        options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        options
            .special_candidate_providers
            .iter()
            .flat_map(|provider| provider.provide_candidates(self, input_data, options))
            .collect()
    }

    /// `getUniqueCandidate(_:seenCandidates:)`: 変換候補の重複を除去する関数。
    pub(crate) fn get_unique_candidate(
        candidates: impl IntoIterator<Item = Candidate>,
        seen_candidates: &HashSet<String>,
    ) -> Vec<Candidate> {
        let mut result: Vec<Candidate> = Vec::new();
        let mut text_index: HashMap<String, usize> = HashMap::new();
        for candidate in candidates {
            if candidate.text.is_empty() {
                continue;
            }
            let key = key_of(&candidate.text);
            if seen_candidates.contains(&key) {
                continue;
            }
            if let Some(&index) = text_index.get(&key) {
                let existing = unwrap_or_trap(result.get_mut(index));
                if existing.value < candidate.value || existing.ruby_count < candidate.ruby_count {
                    *existing = candidate;
                }
            } else {
                text_index.insert(key, result.len());
                result.push(candidate);
            }
        }
        result
    }

    /// `Set(candidates.map(\.text))`
    pub(crate) fn text_set<'a>(texts: impl IntoIterator<Item = &'a str>) -> HashSet<String> {
        texts.into_iter().map(key_of).collect()
    }

    /// `getUniquePostCompositionPredictionCandidate(_:seenCandidates:)`
    pub(crate) fn get_unique_post_composition_prediction_candidate(
        candidates: impl IntoIterator<Item = PostCompositionPredictionCandidate>,
        seen_candidates: &HashSet<String>,
    ) -> Vec<PostCompositionPredictionCandidate> {
        let mut result: Vec<PostCompositionPredictionCandidate> = Vec::new();
        for candidate in candidates {
            if candidate.text.is_empty() || seen_candidates.contains(&key_of(&candidate.text)) {
                continue;
            }
            if let Some(index) = result
                .iter()
                .position(|item| same_string(&item.text, &candidate.text))
            {
                let existing = unwrap_or_trap(result.get_mut(index));
                if existing.value < candidate.value {
                    *existing = candidate;
                }
            } else {
                result.push(candidate);
            }
        }
        result
    }

    /// `mergeStableCandidates(stableCandidates:otherCandidates:limit:)`
    pub(crate) fn merge_stable_candidates(
        stable_candidates: &[Candidate],
        other_candidates: &[Candidate],
        limit: isize,
    ) -> Vec<Candidate> {
        if limit <= 0 {
            return Vec::new();
        }
        let mut unique_stable_candidates =
            Self::get_unique_candidate(stable_candidates.iter().cloned(), &HashSet::new());
        let limit_count = super::util::to_index(limit);
        if unique_stable_candidates.len() >= limit_count {
            unique_stable_candidates.truncate(limit_count);
            return unique_stable_candidates;
        }
        let seen_candidates =
            Self::text_set(unique_stable_candidates.iter().map(|c| c.text.as_str()));
        let additional_candidates = super::util::min_count(
            Self::get_unique_candidate(other_candidates.iter().cloned(), &seen_candidates),
            limit - super::util::to_isize(unique_stable_candidates.len()),
            |a, b| a.value > b.value,
        );
        unique_stable_candidates.extend(additional_candidates);
        unique_stable_candidates
    }

    /// `getEnglishDictionaryCandidates(ruby:inputCount:penalty:)`: 英字readingを持つ辞書候補を取得する。
    pub fn get_english_dictionary_candidates(
        &mut self,
        ruby: &str,
        input_count: isize,
        penalty: PValue,
    ) -> Vec<Candidate> {
        if !ruby.is_english_dictionary_prefix() {
            return Vec::new();
        }
        let entries = self
            .converter
            .dicdata_store
            .get_english_prediction_dicdata(ruby, &mut self.dicdata_store_state);
        let candidates: Vec<Candidate> = entries
            .into_iter()
            .filter(|entry| {
                entry.ruby.is_english_dictionary_word() && entry.word.is_english_dictionary_word()
            })
            .map(|entry| {
                Candidate::simple(
                    entry.word.clone(),
                    entry.value() + penalty,
                    ComposingCount::InputCount(input_count),
                    entry.mid,
                    vec![entry],
                )
            })
            .collect();
        sorted_by_less(
            &Self::get_unique_candidate(candidates, &HashSet::new()),
            |a, b| {
                if a.value != b.value {
                    return a.value > b.value;
                }
                string_less(&a.text, &b.text)
            },
        )
    }

    /// `getForeignPredictionCandidate(inputData:language:penalty:)`: 外国語への予測変換候補を生成する関数
    pub(crate) fn get_foreign_prediction_candidate(
        &mut self,
        input_data: &ComposingText,
        language: &str,
        penalty: PValue,
    ) -> Vec<Candidate> {
        let input_count = super::util::to_isize(input_data.input().len());
        match language {
            "en-US" => {
                let mut result: Vec<Candidate> = Vec::new();
                let ruby = ruby_of_characters(input_data);
                let range = (0, ruby.encode_utf16().count());
                if !ruby.is_english_dictionary_prefix() {
                    return result;
                }
                result = self.get_english_dictionary_candidates(&ruby, input_count, penalty);
                if ruby.only_roman_alphabet()
                    && let Some(completions) = self.checker.completions(range, &ruby, language)
                {
                    if !completions.is_empty() {
                        let data = vec![element_from_ruby(
                            ruby.as_str(),
                            CIDData::固有名詞.cid(),
                            MIDData::一般.mid(),
                            penalty,
                        )];
                        result.push(Candidate::simple(
                            ruby.as_str(),
                            penalty,
                            ComposingCount::InputCount(input_count),
                            MIDData::一般.mid(),
                            data,
                        ));
                    }
                    let mut value: PValue = -5.0 + penalty;
                    let delta: PValue = -10.0 / completions.len() as PValue;
                    for word in &completions {
                        result.push(Self::completion_candidate(word, value, input_count));
                        value += delta;
                    }
                }
                sorted_by_less(
                    &Self::get_unique_candidate(result, &HashSet::new()),
                    |a, b| {
                        if a.value != b.value {
                            return a.value > b.value;
                        }
                        string_less(&a.text, &b.text)
                    },
                )
            }
            "el" => {
                let mut result: Vec<Candidate> = Vec::new();
                let ruby = ruby_of_characters(input_data);
                let range = (0, ruby.encode_utf16().count());
                if let Some(completions) = self.checker.completions(range, &ruby, language) {
                    if !completions.is_empty() {
                        let data = vec![element_from_ruby(
                            ruby.as_str(),
                            CIDData::固有名詞.cid(),
                            MIDData::一般.mid(),
                            penalty,
                        )];
                        result.push(Candidate::simple(
                            ruby.as_str(),
                            penalty,
                            ComposingCount::InputCount(input_count),
                            MIDData::一般.mid(),
                            data,
                        ));
                    }
                    let mut value: PValue = -5.0 + penalty;
                    let delta: PValue = -10.0 / completions.len() as PValue;
                    for word in &completions {
                        result.push(Self::completion_candidate(word, value, input_count));
                        value += delta;
                    }
                }
                result
            }
            _ => Vec::new(),
        }
    }

    fn completion_candidate(word: &str, value: PValue, input_count: isize) -> Candidate {
        let data = vec![element_from_ruby(
            word,
            CIDData::固有名詞.cid(),
            MIDData::一般.mid(),
            value,
        )];
        Candidate::simple(
            word,
            value,
            ComposingCount::InputCount(input_count),
            MIDData::一般.mid(),
            data,
        )
    }

    /// `getPredictionCandidate(_:composingText:options:prefixText:)`: 予測変換候補を生成する関数
    pub(crate) fn get_prediction_candidate(
        &mut self,
        best_candidate_data_for_prediction: CandidateData,
        composing_text: &ComposingText,
        options: &ConvertRequestOptions,
        prefix_text: Option<&str>,
    ) -> Vec<Candidate> {
        // 予測変換は次の方針で行う。
        // prepart: 前半文節 lastPart: 最終文節とする。
        // まず、lastPartがnilであるところから始める
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut prepart = best_candidate_data_for_prediction;
        let mut lastpart: Option<(ClauseDataUnit, PValue)> = None;
        let mut count = 0;
        loop {
            if count == 2 {
                break;
            }
            if prepart.is_empty() {
                break;
            }
            if let Some(old_last_part) = lastpart.clone() {
                // 現在の最終分節をもう1つ取得
                let last_unit = unwrap_or_trap(prepart.clauses.pop());
                let mut new_unit = last_unit.0.clone();
                new_unit.merge(&old_last_part.0);
                let new_value = last_unit.1 + old_last_part.1;
                let new_last_part = (new_unit, new_value);
                let predictions = self.converter.get_prediction_candidates(
                    composing_text,
                    &prepart,
                    &new_last_part.0,
                    5,
                    &mut self.dicdata_store_state,
                );
                lastpart = Some(new_last_part);
                // 結果がemptyでなければ
                if !predictions.is_empty() {
                    candidates.extend(predictions);
                    count += 1;
                }
            } else {
                // 最終分節を取得
                lastpart = prepart.clauses.pop();
                let last = unwrap_or_trap(lastpart.as_ref());
                // 予測変換を受け取る
                let predictions = self.converter.get_prediction_candidates(
                    composing_text,
                    &prepart,
                    &last.0,
                    5,
                    &mut self.dicdata_store_state,
                );
                // 結果がemptyでなければ
                if !predictions.is_empty() {
                    candidates.extend(predictions);
                    count += 1;
                }
            }
        }
        // 入力全体を使って予測候補を作る
        if !prepart.is_empty()
            && let Some(lastpart) = &lastpart
        {
            let mut units = prepart.clauses.iter();
            let mut full_clause = unwrap_or_trap(units.next()).0.clone();
            for unit in units {
                full_clause.merge(&unit.0);
            }
            full_clause.merge(&lastpart.0);
            let empty_prepart = CandidateData::new(Vec::new(), Vec::new());
            let predictions = self.converter.get_prediction_candidates(
                composing_text,
                &empty_prepart,
                &full_clause,
                5,
                &mut self.dicdata_store_state,
            );
            // 入力中の本文と候補なので、debug feature のときだけ出す
            swift_utils::debug!(full_clause.text, format!("{:?}", predictions));
            candidates.extend(predictions);
        }
        // 辞書の予測は最後の文節を読みで引き直すため、先頭の表記を含まない候補が出る。それは除く
        if let Some(prefix_text) = prefix_text {
            candidates.retain(|candidate| has_prefix_string(&candidate.text, prefix_text));
        }
        if !candidates.is_empty() {
            return candidates;
        }
        if !(options.zenzai_mode.enabled && options.experimental_zenzai_predictive_input) {
            return Vec::new();
        }
        let left_side_context: String = match &options.zenzai_mode.version_dependent_mode {
            ZenzaiVersionDependentMode::V2(mode) => {
                mode.left_side_context.clone().unwrap_or_default()
            }
            ZenzaiVersionDependentMode::V3(mode) => {
                mode.left_side_context.clone().unwrap_or_default()
            }
        };

        let input_style = composing_text
            .input()
            .last()
            .map_or(InputStyle::Direct, |element| element.input_style.clone());
        let (predicted_text, suffix_count) = self.predict_next_input_text(
            &left_side_context,
            composing_text,
            10,
            1,
            Some(3.0),
            options,
            &input_style,
            false,
        );
        if predicted_text.is_empty() {
            return Vec::new();
        }

        let insert_text = if input_style == InputStyle::Roman2Kana {
            predicted_text.to_hiragana()
        } else {
            predicted_text
        };
        let mut predicted_composing_text = composing_text.clone();
        if suffix_count > 0 {
            predicted_composing_text.delete_backward_from_cursor_position(suffix_count);
        }
        predicted_composing_text.insert_str_at_cursor_position(&insert_text, &input_style);

        let mut fallback_options = options.clone();
        fallback_options.require_japanese_prediction = PredictionMode::Disabled;
        fallback_options.require_english_prediction = PredictionMode::Disabled;
        // 別セッションで変換候補を生成
        let predicted_result = self.with_scratch_session(|this| {
            this.request_candidates(&predicted_composing_text, &fallback_options)
        });
        let Some(first_candidate) = predicted_result.main_results.into_iter().next() else {
            return Vec::new();
        };
        if let Some(prefix_text) = prefix_text
            && !has_prefix_string(&first_candidate.text, prefix_text)
        {
            return Vec::new();
        }
        vec![first_candidate]
    }

    /// `getTopLevelAdditionalCandidate(_:options:)`: トップレベルに追加する付加的な変換候補を生成する関数
    pub(crate) fn get_top_level_additional_candidate(
        &mut self,
        input_data: &ComposingText,
        options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        let mut candidates: Vec<Candidate> = Vec::new();
        if options.english_candidate_in_roman2kana_input
            && input_data
                .input()
                .iter()
                .all(|element| match &element.piece {
                    InputPiece::Character(character) => is_ascii_character(character),
                    _ => false,
                })
        {
            candidates.extend(self.get_foreign_prediction_candidate(input_data, "en-US", -10.0));
        }
        candidates
    }

    /// `getKatakanaScore(_:)`: 部分がカタカナである可能性を調べる。小さいほどよい。
    pub(crate) fn get_katakana_score(katakana: &str) -> PValue {
        let mut score: PValue = 1.0;
        // テキスト分析によってこれらのカタカナが入っている場合カタカナ語である可能性が高いと分かった。
        for c in characters(katakana) {
            if character_in(&c, "プヴペィフ") {
                score *= 0.5;
            } else if character_in(&c, "ュピポ") {
                score *= 0.6;
            } else if character_in(&c, "パォグーム") {
                score *= 0.7;
            }
        }
        score
    }

    /// `getAdditionalCandidate(_:options:)`: 付加的な変換候補を生成する関数
    pub(crate) fn get_additional_candidate(
        input_data: &ComposingText,
        options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        let mut candidates: Vec<Candidate> = Vec::new();
        let string = input_data.convert_target().to_katakana();
        let composing_count =
            ComposingCount::InputCount(super::util::to_isize(input_data.input().len()));
        {
            // カタカナ
            let value = -14.0 * Self::get_katakana_score(&string);
            let data = element_from_ruby(
                string.as_str(),
                CIDData::固有名詞.cid(),
                MIDData::一般.mid(),
                value,
            );
            candidates.push(Candidate::simple(
                string.as_str(),
                value,
                composing_count.clone(),
                MIDData::一般.mid(),
                vec![data],
            ));
        }
        let hiragana_string = string.to_hiragana();
        {
            // ひらがな
            let data = element(
                hiragana_string.as_str(),
                string.as_str(),
                CIDData::固有名詞.cid(),
                MIDData::一般.mid(),
                -14.5,
            );
            candidates.push(Candidate::simple(
                hiragana_string.as_str(),
                -14.5,
                composing_count.clone(),
                MIDData::一般.mid(),
                vec![data],
            ));
        }
        {
            // 大文字
            let word = swift_uppercased(&string);
            let data = element(
                word.as_str(),
                string.as_str(),
                CIDData::固有名詞.cid(),
                MIDData::一般.mid(),
                -15.0,
            );
            candidates.push(Candidate::simple(
                word.as_str(),
                -14.6,
                composing_count.clone(),
                MIDData::一般.mid(),
                vec![data],
            ));
        }
        if options.full_width_roman_candidate {
            // 全角英数字
            let word = super::width_transform::fullwidth_to_halfwidth(&string, true);
            let data = element(
                word.as_str(),
                string.as_str(),
                CIDData::固有名詞.cid(),
                MIDData::一般.mid(),
                -15.0,
            );
            candidates.push(Candidate::simple(
                word.as_str(),
                -14.7,
                composing_count.clone(),
                MIDData::一般.mid(),
                vec![data],
            ));
        }
        if options.half_width_kana_candidate {
            // 半角カタカナ
            let word = super::width_transform::fullwidth_to_halfwidth(&string, false);
            let data = element(
                word.as_str(),
                string.as_str(),
                CIDData::固有名詞.cid(),
                MIDData::一般.mid(),
                -15.0,
            );
            candidates.push(Candidate::simple(
                word.as_str(),
                -15.0,
                composing_count,
                MIDData::一般.mid(),
                vec![data],
            ));
        }

        candidates
    }

    /// `prefixText(of:)`: `Candidate.text` がテンプレート展開済みでも、辞書内の表記を使って制約できるようにする。
    pub(crate) fn prefix_text_of(candidate: &Candidate) -> String {
        let dictionary_text: String = candidate
            .data
            .iter()
            .map(|element| element.word.as_str())
            .collect();
        if dictionary_text.is_empty() {
            candidate.text.clone()
        } else {
            dictionary_text
        }
    }

    /// `candidates(_:matchingPrefix:)`
    pub(crate) fn candidates_matching_prefix(
        candidates: Vec<Candidate>,
        prefix_text: Option<&str>,
    ) -> Vec<Candidate> {
        let Some(prefix_text) = prefix_text else {
            return candidates;
        };
        candidates
            .into_iter()
            .filter(|candidate| has_prefix_string(&candidate.text, prefix_text))
            .collect()
    }

    /// `prepareCandidateForResult(_:prefixCandidate:)`: 確定済みのテンプレート部分は再展開せず、その表示を維持して残りだけを展開する。
    pub(crate) fn prepare_candidate_for_result(
        &self,
        candidate: &mut Candidate,
        prefix_candidate: Option<&Candidate>,
    ) {
        candidate.with_actions(self.get_appropriate_actions(candidate));
        if let Some(prefix_candidate) = prefix_candidate {
            let raw_prefix_text = Self::prefix_text_of(prefix_candidate);
            if !same_string(&raw_prefix_text, &prefix_candidate.text)
                && has_prefix_string(&candidate.text, &raw_prefix_text)
            {
                let rest = super::util::drop_first(&candidate.text, count_of(&raw_prefix_text));
                candidate.text = format!("{}{rest}", prefix_candidate.text);
                candidate.is_learning_target = false;
            }
        }
        candidate.parse_template();
    }

    /// `result.data` の読みを連結する（`checkRuby` 用）
    pub(crate) fn ruby_of_data(data: &[DicdataElement]) -> String {
        data.iter().map(|element| element.ruby.as_str()).collect()
    }
}

/// `"..." .contains(c)`: `String.contains(Character)`（書記素単位で一致）
fn character_in(character: &Character, set: &str) -> bool {
    characters(set).iter().any(|c| c == character)
}
