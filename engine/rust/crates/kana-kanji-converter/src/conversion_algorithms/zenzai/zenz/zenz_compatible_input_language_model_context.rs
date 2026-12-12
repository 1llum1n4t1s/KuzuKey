//! `Zenz/ZenzCompatibleInputLanguageModelContext.swift`

use efficient_ngram::{EfficientNGram, ZenzTokenizer};
use swift_utils::{Character, characters};

use super::neural_runtime::NeuralToken;
use super::utf8_strict;
use super::zenz_context::ZenzContext;

/// `struct ZenzFiniteHistoryCacheDescriptor`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ZenzFiniteHistoryCacheDescriptor {
    pub namespace: String,
    pub token_limit: isize,
}

/// `protocol ZenzCompatibleInputLanguageModelContext`
///
/// typo correction から見た入力言語モデルの共通インターフェース。
/// 文字列の token 化、語彙の参照、次 token の対数確率分布の取得だけを抽象化する。
/// Swift では `nextLogProbs` が `func`（参照型の内部状態を使う）だが、Rust では `&mut self` にする。
pub trait ZenzCompatibleInputLanguageModelContext {
    fn vocab_size(&self) -> usize;
    fn encode_raw(&self, text: &str) -> Vec<i64>;
    fn token_to_single_character(&self, token_id: i64) -> Option<Character>;
    fn next_log_probs(
        &mut self,
        prompt_token_ids: &[i64],
        emitted_token_ids: &[i64],
    ) -> Option<Vec<f32>>;
    /// 既定は `nil`
    fn finite_history_cache_descriptor(&self) -> Option<ZenzFiniteHistoryCacheDescriptor> {
        None
    }
}

/// `struct NGramContext`
pub struct NGramContext {
    model: EfficientNGram,
    tokenizer: ZenzTokenizer,
    cache_namespace: String,
    history_token_limit: isize,
}

impl NGramContext {
    /// `init(model:cacheNamespace:historyTokenLimit:tokenizer:)`
    #[must_use]
    pub fn new(
        model: EfficientNGram,
        cache_namespace: String,
        history_token_limit: isize,
        tokenizer: ZenzTokenizer,
    ) -> Self {
        Self {
            model,
            tokenizer,
            cache_namespace,
            history_token_limit,
        }
    }

    fn normalize_log_probs(values: &[f32]) -> Vec<f32> {
        // `values.max()`: 空なら nil。NaN の扱いは Swift の `max()`（`<` による比較）と同じ。
        let Some(first) = values.first() else {
            return values.to_vec();
        };
        let mut max_log_prob = *first;
        for value in values.iter().skip(1) {
            if max_log_prob < *value {
                max_log_prob = *value;
            }
        }
        let mut normalized = values.to_vec();
        let mut sum_exp: f32 = 0.0;
        for value in &normalized {
            sum_exp += (*value - max_log_prob).exp();
        }
        let log_sum_exp = max_log_prob + sum_exp.ln();
        for value in &mut normalized {
            *value -= log_sum_exp;
        }
        normalized
    }
}

impl ZenzCompatibleInputLanguageModelContext for NGramContext {
    fn vocab_size(&self) -> usize {
        self.tokenizer.vocab_size()
    }

    fn finite_history_cache_descriptor(&self) -> Option<ZenzFiniteHistoryCacheDescriptor> {
        Some(ZenzFiniteHistoryCacheDescriptor {
            namespace: self.cache_namespace.clone(),
            token_limit: self.history_token_limit,
        })
    }

    fn encode_raw(&self, text: &str) -> Vec<i64> {
        self.tokenizer.encode(text)
    }

    fn token_to_single_character(&self, token_id: i64) -> Option<Character> {
        let text = self.tokenizer.decode(&[token_id]);
        let chars = characters(&text);
        if chars.len() != 1 {
            return None;
        }
        chars.into_iter().next()
    }

    fn next_log_probs(
        &mut self,
        prompt_token_ids: &[i64],
        emitted_token_ids: &[i64],
    ) -> Option<Vec<f32>> {
        let all: Vec<i64> = prompt_token_ids
            .iter()
            .chain(emitted_token_ids.iter())
            .copied()
            .collect();
        let probs = self.model.bulk_predict(&all);
        if probs.len() != self.vocab_size() {
            return None;
        }
        let log_probs: Vec<f32> = probs
            .iter()
            .map(|probability| {
                let value = *probability as f32;
                // `max(Float($0), 1e-20)`: 比較は Swift の `max` と同じ（等しければ後ろ）
                let clamped = if value > 1e-20_f32 { value } else { 1e-20_f32 };
                clamped.ln()
            })
            .collect();
        Some(Self::normalize_log_probs(&log_probs))
    }
}

impl ZenzCompatibleInputLanguageModelContext for ZenzContext {
    fn vocab_size(&self) -> usize {
        Self::vocab_size(self)
    }

    fn encode_raw(&self, text: &str) -> Vec<i64> {
        Self::encode_raw(self, text, false, false)
            .into_iter()
            .map(i64::from)
            .collect()
    }

    fn token_to_single_character(&self, token_id: i64) -> Option<Character> {
        let token = NeuralToken::try_from(token_id).ok()?;
        let piece = self.token_to_piece(token);
        let text = utf8_strict(&piece)?;
        let chars = characters(&text);
        if chars.len() != 1 {
            return None;
        }
        chars.into_iter().next()
    }

    fn next_log_probs(
        &mut self,
        prompt_token_ids: &[i64],
        emitted_token_ids: &[i64],
    ) -> Option<Vec<f32>> {
        let full_token_ids: Vec<NeuralToken> = prompt_token_ids
            .iter()
            .chain(emitted_token_ids.iter())
            // INFALLIBLE: Swift の `NeuralToken($0)` は Int32 に収まらないと停止する。収まる値だけが来る。
            .map(|id| NeuralToken::try_from(*id).unwrap_or(NeuralToken::MAX))
            .collect();
        if full_token_ids.is_empty() {
            return None;
        }
        let start_offset = full_token_ids.len() - 1;
        let logits = self.input_prediction_logits(&full_token_ids, start_offset)?;
        let vocab_size = Self::vocab_size(self);
        let mut logit_values: Vec<f32> = vec![0.0; vocab_size];
        let mut max_logit: f32 = f32::NEG_INFINITY;
        for (index, slot) in logit_values.iter_mut().enumerate() {
            // INFALLIBLE: ロジットは語彙数の行を 1 つ持つ。範囲外なら Swift も停止する。
            let value = *super::super::super::trap::at_ref(&logits, index);
            *slot = value;
            if value > max_logit {
                max_logit = value;
            }
        }
        let mut sum_exp: f32 = 0.0;
        for value in &logit_values {
            sum_exp += (*value - max_logit).exp();
        }
        let log_sum_exp = max_logit + sum_exp.ln();
        for value in &mut logit_values {
            *value -= log_sum_exp;
        }
        Some(logit_values)
    }
}
