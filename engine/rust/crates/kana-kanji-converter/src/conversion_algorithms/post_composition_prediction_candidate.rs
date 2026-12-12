//! `ConversionAlgorithms/PostCompositionPredictionCandidate.swift`

use swift_utils::nfc;

use super::trap::unwrap_or_trap;
use crate::PValue;
use crate::converter_api::Candidate;
use crate::dictionary_management::dicdata_store::DicdataStore;
use crate::dictionary_management::entry::{DicdataElement, MIDData};
use crate::input_management::ComposingCount;

/// `PostCompositionPredictionCandidate.PredictionType`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PredictionType {
    Additional {
        data: Vec<DicdataElement>,
    },
    Replacement {
        target_data: Vec<DicdataElement>,
        replacement_data: Vec<DicdataElement>,
    },
}

/// 確定後予測変換候補を表す型
#[derive(Clone, Debug)]
pub struct PostCompositionPredictionCandidate {
    pub text: String,
    pub value: PValue,
    /// 元の `type`
    pub prediction_type: PredictionType,
    /// 確定後予測変換を終了すべきか否か。句点では終了する。
    pub is_terminal: bool,
}

impl PostCompositionPredictionCandidate {
    /// `init(text:value:type:)`
    #[must_use]
    pub fn new(text: impl Into<String>, value: PValue, prediction_type: PredictionType) -> Self {
        let text = text.into();
        let normalized = nfc(&text);
        let is_terminal = ["。", ".", "．"]
            .iter()
            .any(|terminal| nfc(terminal) == normalized);
        drop(normalized);
        Self {
            text,
            value,
            prediction_type,
            is_terminal,
        }
    }

    /// `join(to:)`
    #[must_use]
    pub fn join(&self, to: &Candidate) -> Candidate {
        let mut candidate = to.clone();
        match &self.prediction_type {
            PredictionType::Additional { data } => {
                for element in data {
                    candidate.text.push_str(&element.word);
                    candidate.data.push(element.clone());
                }
                candidate.value = self.value;
                candidate.composing_count =
                    ComposingCount::SurfaceCount(candidate.ruby_count as isize);
                candidate.last_mid = data
                    .iter()
                    .rev()
                    .find(|element| DicdataStore::include_mm_value_calculation(element))
                    .map_or(candidate.last_mid, |element| element.mid);
                candidate
            }
            PredictionType::Replacement {
                target_data,
                replacement_data,
            } => {
                // `removeLast(_:)` は個数が足りないと停止する
                let kept = unwrap_or_trap(candidate.data.len().checked_sub(target_data.len()));
                candidate.data.truncate(kept);
                candidate.data.extend(replacement_data.iter().cloned());
                candidate.text = candidate
                    .data
                    .iter()
                    .map(|element| element.word.as_str())
                    .collect();
                candidate.value = self.value;
                candidate.last_mid = candidate
                    .data
                    .iter()
                    .rev()
                    .find(|element| DicdataStore::include_mm_value_calculation(element))
                    .map_or(MIDData::Bos.mid(), |element| element.mid);
                candidate.composing_count =
                    ComposingCount::SurfaceCount(candidate.ruby_count as isize);
                candidate
            }
        }
    }

    /// `lastData`
    #[must_use]
    pub fn last_data(&self) -> Option<&DicdataElement> {
        match &self.prediction_type {
            PredictionType::Additional { data } => data.last(),
            PredictionType::Replacement {
                replacement_data, ..
            } => replacement_data.last(),
        }
    }
}
