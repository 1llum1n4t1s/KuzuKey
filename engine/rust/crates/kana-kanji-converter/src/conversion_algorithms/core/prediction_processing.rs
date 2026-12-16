//! `ConversionAlgorithms/Core/PredictionProcessing.swift`: 確定後の予測変換に関係する実装

use swift_utils::array_utils::has_prefix;
use swift_utils::characters;

use super::super::kana2kanji::Kana2Kanji;
use super::super::post_composition_prediction_candidate::{
    PostCompositionPredictionCandidate, PredictionType,
};
use super::super::trap::{at_ref, to_index};
use crate::PValue;
use crate::converter_api::Candidate;
use crate::dictionary_management::dicdata_store::DicdataStore;
use crate::dictionary_management::dicdata_store_state::DicdataStoreState;
use crate::dictionary_management::entry::{CIDData, DicdataElement, MIDData};
use crate::input_management::ComposingCount;

impl Kana2Kanji {
    /// `mergeCandidates(_:_:)`
    #[must_use]
    pub fn merge_candidates(&mut self, left: &Candidate, right: &Candidate) -> Candidate {
        let (Some(left_last), Some(right_first)) = (left.data.last(), right.data.first()) else {
            return Candidate::simple(
                format!("{}{}", left.text, right.text),
                left.value + right.value,
                ComposingCount::composite(
                    left.composing_count.clone(),
                    right.composing_count.clone(),
                ),
                right.last_mid,
                left.data.iter().chain(right.data.iter()).cloned().collect(),
            );
        };
        let cc_value = self
            .dicdata_store
            .get_cc_value(left_last.lcid, right_first.lcid);
        let include_mm_value_calculation = DicdataStore::include_mm_value_calculation(right_first);
        let mm_value: PValue = if include_mm_value_calculation {
            self.dicdata_store
                .get_mm_value(left.last_mid, right_first.mid)
        } else {
            0.0
        };
        let new_value = left.value + mm_value + cc_value + right.value;
        Candidate::simple(
            format!("{}{}", left.text, right.text),
            new_value,
            ComposingCount::composite(left.composing_count.clone(), right.composing_count.clone()),
            right.last_mid,
            left.data.iter().chain(right.data.iter()).cloned().collect(),
        )
    }

    /// `getPredictionCandidates(prepart:N_best:dicdataStoreState:)`（確定後の予測変換）。
    /// ComposingText を取る `getPredictionCandidates` と区別するため、名前に `post_composition` を付けた。
    pub fn get_post_composition_prediction_candidates(
        &mut self,
        prepart: &Candidate,
        n_best: usize,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Vec<PostCompositionPredictionCandidate> {
        let mut result: Vec<PostCompositionPredictionCandidate> = Vec::new();
        let mut count: usize = 1;
        let mut prefix_candidate = prepart.clone();
        prefix_candidate.actions = Vec::new();
        let mut prefix_candidate_data = prepart.data.clone();
        let mut total_word = String::new();
        let mut total_ruby = String::new();
        let mut total_data: Vec<DicdataElement> = Vec::new();
        while count <= prepart.data.len().min(3)
            && let Some(element) = prefix_candidate_data.pop()
        {
            // prefixCandidateを更新する
            {
                prefix_candidate.value -= element.value();
                prefix_candidate.value -= self.dicdata_store.get_cc_value(
                    prefix_candidate_data
                        .last()
                        .map_or(CIDData::Bos.cid(), |last| last.rcid),
                    element.lcid,
                );
                if DicdataStore::include_mm_value_calculation(&element) {
                    let previous_mid = prefix_candidate_data
                        .iter()
                        .rev()
                        .find(|data| DicdataStore::include_mm_value_calculation(data))
                        .map_or(MIDData::Bos.mid(), |data| data.mid);
                    prefix_candidate.last_mid = previous_mid;
                    prefix_candidate.value -=
                        self.dicdata_store.get_mm_value(previous_mid, element.mid);
                }
                prefix_candidate.data.clone_from(&prefix_candidate_data);

                prefix_candidate.text = prefix_candidate_data
                    .iter()
                    .map(|data| data.word.as_str())
                    .collect();
                prefix_candidate.composing_count = ComposingCount::SurfaceCount(
                    prefix_candidate_data
                        .iter()
                        .map(|data| characters(&data.ruby).len())
                        .sum::<usize>() as isize,
                );
            }

            total_word.insert_str(0, &element.word);
            total_ruby.insert_str(0, &element.ruby);
            total_data.insert(0, element);
            let total_word_chars = characters(&total_word);
            let dicdata: Vec<DicdataElement> = self
                .dicdata_store
                .get_prediction_louds_dicdata(&total_ruby, dicdata_store_state, false)
                .into_iter()
                .filter(|data| {
                    *at_ref(
                        DicdataStore::prediction_usable(),
                        to_index(CIDData::base(data.rcid)),
                    ) && has_prefix(&characters(&data.word), &total_word_chars)
                })
                .collect();

            let cc_latter = self.dicdata_store.get_cc_latter(
                prefix_candidate_data
                    .last()
                    .map_or(CIDData::Bos.cid(), |last| last.rcid),
            );
            for data in dicdata {
                let cc_value = cc_latter.get(to_index(data.lcid));
                let include_mm_value_calculation =
                    DicdataStore::include_mm_value_calculation(&data);
                let mm_value: PValue = if include_mm_value_calculation {
                    self.dicdata_store
                        .get_mm_value(prefix_candidate.last_mid, data.mid)
                } else {
                    0.0
                };
                let w_value = data.value();
                let new_value = prefix_candidate.value + mm_value + cc_value + w_value;
                // 追加すべきindexを取得する
                let lastindex: usize = result
                    .iter()
                    .rposition(|candidate| candidate.value >= new_value)
                    .map_or(0, |position| position + 1);
                if lastindex == n_best {
                    continue;
                }
                // カウントがオーバーしている場合は除去する
                if result.len() >= n_best {
                    result.pop();
                }
                // 共通接頭辞を切り落とす
                let word_chars = characters(&data.word);
                let text: String = word_chars
                    .iter()
                    .skip(total_word_chars.len())
                    .map(swift_utils::Character::as_str)
                    .collect();
                result.insert(
                    lastindex,
                    PostCompositionPredictionCandidate::new(
                        text,
                        new_value,
                        PredictionType::Replacement {
                            target_data: total_data.clone(),
                            replacement_data: vec![data],
                        },
                    ),
                );
            }
            count += 1;
        }
        result
    }

    /// `getZeroHintPredictionCandidates(preparts:N_best:)`: 入力がない状態から、妥当な候補を探す。
    ///
    /// 「食べちゃ-てる」「食べちゃ-いる」などの間抜けな候補を返すことが多いため、学習によるもの以外を無効化している。
    pub fn get_zero_hint_prediction_candidates(
        &mut self,
        preparts: &[Candidate],
        n_best: usize,
    ) -> Vec<PostCompositionPredictionCandidate> {
        let mut result: Vec<PostCompositionPredictionCandidate> = Vec::new();
        for candidate in preparts {
            if let Some(last) = candidate.data.last() {
                let dicdata = self
                    .dicdata_store
                    .get_zero_hint_prediction_dicdata(last.rcid);
                let cc_latter = self.dicdata_store.get_cc_latter(last.rcid);
                for data in dicdata {
                    let cc_value = cc_latter.get(to_index(data.lcid));
                    let include_mm_value_calculation =
                        DicdataStore::include_mm_value_calculation(&data);
                    let mm_value: PValue = if include_mm_value_calculation {
                        self.dicdata_store
                            .get_mm_value(candidate.last_mid, data.mid)
                    } else {
                        0.0
                    };
                    let w_value = data.value();
                    let new_value = candidate.value + mm_value + cc_value + w_value;

                    // 追加すべきindexを取得する
                    let last_index: usize = result
                        .iter()
                        .rposition(|candidate| candidate.value >= new_value)
                        .map_or(0, |position| position + 1);
                    if last_index == n_best {
                        continue;
                    }
                    // カウントがオーバーしている場合は除去する
                    if result.len() >= n_best {
                        result.pop();
                    }
                    result.insert(
                        last_index,
                        PostCompositionPredictionCandidate::new(
                            data.word.clone(),
                            new_value,
                            PredictionType::Additional { data: vec![data] },
                        ),
                    );
                }
            }
        }
        result
    }
}
