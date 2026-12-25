//! `ConversionAlgorithms/Prediction.swift`: 変換中の予測変換に関する実装

use std::path::PathBuf;
use std::sync::Arc;

use swift_utils::array_utils::suffix_while;
use swift_utils::{Character, StringUtils, characters, has_prefix_string, nfc};

use super::kana2kanji::Kana2Kanji;
use super::lattice::LatticeRange;
use super::trap::{at_ref, sub, to_index};
use crate::PValue;
use crate::converter_api::{Candidate, CandidateData, ClauseDataUnit, ZenzaiVersionDependentMode};
use crate::dictionary_management::affinity::{LeftWords, Role, carry, homophone, role};
use crate::dictionary_management::dicdata_store::DicdataStore;
use crate::dictionary_management::dicdata_store_state::DicdataStoreState;
use crate::dictionary_management::entry::{CIDData, DicdataElement};
use crate::input_management::{
    ComposingCount, ComposingText, InputStyle, InputStyleManager, InputTable, InputTableID,
};

fn join(chars: &[Character]) -> String {
    chars.iter().map(Character::as_str).collect()
}

fn same_string(a: &str, b: &str) -> bool {
    a == b || nfc(a) == nfc(b)
}

/// `String.dropLast(_:)`（`Character` 単位。個数は 0 以上）
fn drop_last(string: &str, count: usize) -> String {
    let chars = characters(string);
    join(sub(&chars, 0..chars.len().saturating_sub(count)))
}

/// `String.dropFirst(_:)`
fn drop_first(string: &str, count: usize) -> String {
    let chars = characters(string);
    join(sub(&chars, count.min(chars.len())..chars.len()))
}

/// `PredictiveInputCacheContext`
#[derive(Clone, Debug)]
pub struct PredictiveInputCacheContext {
    pub left_side_context: String,
    pub input_style: InputStyle,
    pub weight_url: PathBuf,
    pub version_dependent_config: ZenzaiVersionDependentMode,
}

impl PartialEq for PredictiveInputCacheContext {
    fn eq(&self, other: &Self) -> bool {
        same_string(&self.left_side_context, &other.left_side_context)
            && self.input_style == other.input_style
            && self.weight_url == other.weight_url
            && self.version_dependent_config == other.version_dependent_config
    }
}

/// `PredictiveInputCacheEntry`
#[derive(Clone, Debug)]
pub struct PredictiveInputCacheEntry {
    pub context: PredictiveInputCacheContext,
    pub original_convert_target: String,
    pub suffix_count: isize,
    pub predicted_text: String,
}

impl PartialEq for PredictiveInputCacheEntry {
    fn eq(&self, other: &Self) -> bool {
        self.context == other.context
            && same_string(
                &self.original_convert_target,
                &other.original_convert_target,
            )
            && self.suffix_count == other.suffix_count
            && same_string(&self.predicted_text, &other.predicted_text)
    }
}

impl PredictiveInputCacheEntry {
    /// `remainingPrediction(currentConvertTarget:count:)`
    #[must_use]
    pub fn remaining_prediction(
        &self,
        current_convert_target: &str,
        count: isize,
    ) -> Option<String> {
        if count <= 0 {
            return None;
        }
        let original_count = characters(&self.original_convert_target).len();
        let dropped_suffix_count = usize::try_from(self.suffix_count.max(0))
            .unwrap_or(0)
            .min(original_count);
        let base_convert_target = drop_last(&self.original_convert_target, dropped_suffix_count);
        if !has_prefix_string(current_convert_target, &base_convert_target) {
            return None;
        }

        let consumed_insert_text = drop_first(
            current_convert_target,
            characters(&base_convert_target).len(),
        );
        let predicted_insert_text = if self.context.input_style == InputStyle::Roman2Kana {
            self.predicted_text.to_hiragana()
        } else {
            self.predicted_text.clone()
        };
        if !has_prefix_string(&predicted_insert_text, &consumed_insert_text) {
            return None;
        }

        let consumed_count = characters(&consumed_insert_text).len();
        let predicted_chars = characters(&self.predicted_text);
        if consumed_count >= predicted_chars.len() {
            return None;
        }
        let rest = sub(&predicted_chars, consumed_count..predicted_chars.len());
        let take = usize::try_from(count).unwrap_or(0).min(rest.len());
        Some(join(sub(rest, 0..take)))
    }
}

/// `StablePredictionCandidateCacheEntry`
#[derive(Clone, Debug)]
pub struct StablePredictionCandidateCacheEntry {
    pub original_convert_target: String,
    pub suffix_count: isize,
    pub candidates: Vec<Candidate>,
}

impl StablePredictionCandidateCacheEntry {
    /// `compatibleCandidates(currentConvertTarget:baseConvertTarget:possibleNexts:)`
    #[must_use]
    pub fn compatible_candidates(
        &self,
        current_convert_target: &str,
        base_convert_target: &str,
        possible_nexts: &[String],
    ) -> Vec<Candidate> {
        let original_count = characters(&self.original_convert_target).len();
        let dropped_suffix_count = usize::try_from(self.suffix_count.max(0))
            .unwrap_or(0)
            .min(original_count);
        let cached_base_convert_target =
            drop_last(&self.original_convert_target, dropped_suffix_count);
        if !has_prefix_string(base_convert_target, &cached_base_convert_target) {
            return Vec::new();
        }
        let compatible_prefixes: Vec<String> = if possible_nexts.is_empty() {
            vec![current_convert_target.to_katakana()]
        } else {
            possible_nexts
                .iter()
                .map(|next| format!("{base_convert_target}{next}").to_katakana())
                .collect()
        };
        let current_ruby = current_convert_target.to_katakana();
        let mut result: Vec<Candidate> = Vec::new();
        for candidate in &self.candidates {
            let candidate_ruby = if candidate.data.is_empty() {
                candidate.text.to_katakana()
            } else {
                candidate
                    .data
                    .iter()
                    .map(|element| element.ruby.as_str())
                    .collect::<String>()
            };
            if candidate.text.is_empty()
                || same_string(&candidate_ruby, &current_ruby)
                || !compatible_prefixes
                    .iter()
                    .any(|prefix| has_prefix_string(&candidate_ruby, prefix))
            {
                continue;
            }

            let mut updated_candidate = candidate.clone();
            updated_candidate.composing_count =
                ComposingCount::SurfaceCount(characters(current_convert_target).len() as isize);
            result.push(updated_candidate);
        }
        result
    }
}

/// `PredictiveInputSource`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PredictiveInputSource {
    pub base_convert_target: String,
    pub possible_nexts: Vec<String>,
    pub dropped_suffix_count: usize,
}

/// `romanSuffixAndPossibleNexts` の戻り値
struct RomanSuffixInfo {
    base_convert_target: String,
    possible_nexts: Vec<String>,
}

pub(crate) fn is_roman_character(character: &Character) -> bool {
    character.as_str().only_roman_alphabet()
}

// 変換中の予測変換に関する実装
impl Kana2Kanji {
    /// `resolvePredictiveInputSource(composingText:inputStyle:)`
    #[must_use]
    pub fn resolve_predictive_input_source(
        &self,
        composing_text: &ComposingText,
        input_style: &InputStyle,
    ) -> PredictiveInputSource {
        let direct = || PredictiveInputSource {
            base_convert_target: composing_text.convert_target().to_owned(),
            possible_nexts: Vec::new(),
            dropped_suffix_count: 0,
        };
        if *input_style == InputStyle::Direct {
            return direct();
        }

        let table: Arc<InputTable> = match input_style {
            InputStyle::Roman2Kana => {
                InputStyleManager::shared().table(&InputTableID::DefaultRomanToKana)
            }
            InputStyle::Mapped(id) => InputStyleManager::shared().table(id),
            InputStyle::Direct => return direct(),
        };

        if let Some(suffix_info) = Self::roman_suffix_and_possible_nexts(composing_text, &table) {
            let dropped = characters(composing_text.convert_target()).len() as isize
                - characters(&suffix_info.base_convert_target).len() as isize;
            return PredictiveInputSource {
                base_convert_target: suffix_info.base_convert_target,
                possible_nexts: suffix_info.possible_nexts,
                // 元の `Int` は負にもなれるが、`base` は `convertTarget` の接頭辞なので負にならない
                dropped_suffix_count: usize::try_from(dropped).unwrap_or(0),
            };
        }
        direct()
    }

    fn roman_suffix_and_possible_nexts(
        composing_text: &ComposingText,
        table: &InputTable,
    ) -> Option<RomanSuffixInfo> {
        let convert_target = characters(composing_text.convert_target());
        let roman_suffix = suffix_while(&convert_target, is_roman_character);
        if roman_suffix.is_empty() {
            return None;
        }
        let possible_nexts = table
            .possible_nexts(&join(roman_suffix))
            .map(<[String]>::to_vec)
            .unwrap_or_default();
        if possible_nexts.is_empty() {
            return None;
        }
        Some(RomanSuffixInfo {
            base_convert_target: join(sub(
                &convert_target,
                0..convert_target.len() - roman_suffix.len(),
            )),
            possible_nexts,
        })
    }

    /// `getPredictionCandidates(composingText:prepart:lastClause:N_best:dicdataStoreState:)`:
    /// CandidateDataの状態から予測変換候補を取得する関数。
    ///
    /// - `prepart`: CandidateDataで、予測変換候補に至る前の部分。例えば「これはき」の「き」の部分から予測をする場合「これは」の部分がprepart。
    /// - `last_clause`: 「これはき」の「き」の部分
    ///
    /// 「これはき」から「これは今日」に対応する候補などを作って返す。この関数の役割は意味連接の考慮にある。
    pub fn get_prediction_candidates(
        &mut self,
        composing_text: &ComposingText,
        prepart: &CandidateData,
        last_clause: &ClauseDataUnit,
        n_best: usize,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Vec<Candidate> {
        let convert_target_chars = characters(composing_text.convert_target());
        let mut last_ruby = String::new();
        for range in &last_clause.ranges {
            let ruby = match *range {
                LatticeRange::Input { from, to } => ComposingText::get_convert_target(sub(
                    composing_text.input(),
                    to_index(from as i64)..to_index(to as i64),
                ))
                .to_katakana(),
                LatticeRange::Surface { from, to } => {
                    let from = to_index(from as i64);
                    let start = from.min(convert_target_chars.len());
                    let end = (from + (to_index(to as i64) - from)).min(convert_target_chars.len());
                    join(sub(&convert_target_chars, start..end)).to_katakana()
                }
            };
            last_ruby.push_str(&ruby);
        }
        let last_ruby_chars = characters(&last_ruby);
        let last_ruby_count = last_ruby_chars.len();
        let datas: Vec<DicdataElement> = {
            let mut str_ = String::new();
            let prestring: String = prepart
                .clauses
                .iter()
                .map(|(clause, _)| clause.text.as_str())
                .collect();
            let mut count: usize = 0;
            loop {
                if same_string(&prestring, &str_) {
                    break;
                }
                str_.push_str(&at_ref(&prepart.data, count).word);
                count += 1;
            }
            prepart.data.iter().take(count).cloned().collect()
        };

        let osuserdict: Vec<DicdataElement> =
            DicdataStore::get_prefix_match_dynamic_user_dict(&last_ruby, dicdata_store_state);

        let last_candidate: Candidate = if prepart.is_empty() {
            Candidate::simple(
                "",
                0.0,
                ComposingCount::InputCount(0),
                self.dicdata_store.left_mid(),
                Vec::new(),
            )
        } else {
            self.process_clause_candidate(prepart)
        };
        let last_rcid: i64 = last_candidate
            .data
            .last()
            .map_or(CIDData::Bos.cid(), |element| element.rcid);
        let next_lcid: i64 = prepart
            .last_clause()
            .map_or(CIDData::Bos.cid(), |clause| clause.next_lcid);
        let last_mid: i64 = last_candidate.last_mid;
        let composing_count = ComposingCount::composite(
            last_candidate.composing_count.clone(),
            ComposingCount::SurfaceCount(last_ruby_count as isize),
        );
        // `prepart` の値には、捨てた文節の先頭の語への接続と相性が入っているので、どちらも引く
        // 前の部分が空なら、左の文の分は `get_left_value` で足す
        let before = if datas.is_empty() {
            LeftWords::EMPTY
        } else {
            prepart.left_words
        };
        let left_words = datas.iter().fold(before, carry);
        let last_role = datas
            .last()
            .map_or(Role::Break, |last| role(&last.word, last.lcid));
        let affinity_value = |store: &DicdataStore, next: &DicdataElement| {
            let next_role = role(&next.word, next.lcid);
            store.get_affinity_value(&left_words, next_role)
                + store.get_far_value(&left_words, homophone(next))
                + store.get_neighbor_value(last_role, next_role)
        };
        let ignore_affinity_value: PValue = prepart
            .data
            .get(datas.len())
            .map_or(0.0, |next| affinity_value(&self.dicdata_store, next));
        let ignore_cc_value: PValue =
            self.dicdata_store.get_cc_value(last_rcid, next_lcid) + ignore_affinity_value;

        let input_style = composing_text
            .input()
            .last()
            .map_or(InputStyle::Direct, |element| element.input_style.clone());
        let mut dicdata: Vec<DicdataElement> = match &input_style {
            InputStyle::Direct => self.dicdata_store.get_prediction_louds_dicdata(
                &last_ruby,
                dicdata_store_state,
                false,
            ),
            InputStyle::Roman2Kana | InputStyle::Mapped(_) => {
                let table = match &input_style {
                    InputStyle::Mapped(id) => InputStyleManager::shared().table(id),
                    _ => InputStyleManager::shared().table(&InputTableID::DefaultRomanToKana),
                };
                let roman = suffix_while(&last_ruby_chars, is_roman_character);
                if roman.is_empty() {
                    self.dicdata_store.get_prediction_louds_dicdata(
                        &last_ruby,
                        dicdata_store_state,
                        false,
                    )
                } else {
                    let ruby_chars = sub(&last_ruby_chars, 0..last_ruby_chars.len() - roman.len());
                    if ruby_chars.is_empty() {
                        Vec::new()
                    } else {
                        let ruby = join(ruby_chars);
                        let possible_nexts: Vec<String> = table
                            .possible_nexts(&join(roman))
                            .unwrap_or_default()
                            .iter()
                            .map(|next| format!("{ruby}{next}"))
                            .collect();
                        let mut dicdata: Vec<DicdataElement> = Vec::new();
                        for key in &possible_nexts {
                            dicdata.extend(self.dicdata_store.get_prediction_louds_dicdata(
                                key,
                                dicdata_store_state,
                                true,
                            ));
                        }
                        dicdata
                    }
                }
            }
        };

        // 読み全体が覚えた語 1 つなら、選んだ表記をそのまま先頭に出す
        if !datas.is_empty() {
            dicdata.retain(|data| !self.dicdata_store.overrides_sentence(data, &last_ruby));
        }

        let mut result: Vec<Candidate> = Vec::new();
        let cc_latter = self.dicdata_store.get_cc_latter(last_rcid);
        for data in dicdata.iter().chain(osuserdict.iter()) {
            let include_mm_value_calculation = DicdataStore::include_mm_value_calculation(data);
            let mm_value: PValue = if include_mm_value_calculation {
                self.dicdata_store.get_mm_value(last_mid, data.mid)
            } else {
                0.0
            };
            let cc_value: PValue = cc_latter.get(to_index(data.lcid))
                + affinity_value(&self.dicdata_store, data)
                // 前の部分が空なら、確定した文の続きになる
                + if datas.is_empty() {
                    self.dicdata_store.get_left_value(data)
                } else {
                    0.0
                }
                + self.dicdata_store.get_eos_value(data.rcid);
            // 文字数差をペナルティとする
            let penalty: PValue = -(characters(&data.ruby).len().wrapping_sub(last_ruby_count)
                as isize as PValue)
                * 1.0;
            let w_value: PValue = data.value();
            let new_value: PValue =
                last_candidate.value + mm_value + cc_value + w_value + penalty - ignore_cc_value;
            // 追加すべきindexを取得する
            let lastindex: usize = result
                .iter()
                .rposition(|candidate| candidate.value >= new_value)
                .map_or(0, |position| position + 1);
            if lastindex >= n_best {
                continue;
            }
            let mut nodedata: Vec<DicdataElement> = datas.clone();
            nodedata.push(data.clone());
            let candidate = Candidate::simple(
                format!("{}{}", last_candidate.text, data.word),
                new_value,
                composing_count.clone(),
                if include_mm_value_calculation {
                    data.mid
                } else {
                    last_mid
                },
                nodedata,
            );
            // カウントがオーバーしそうな場合は除去する
            if result.len() >= n_best {
                result.pop();
            }
            // removeしてからinsertした方が速い (insertはO(N)なので)
            result.insert(lastindex, candidate);
        }

        result
    }
}
