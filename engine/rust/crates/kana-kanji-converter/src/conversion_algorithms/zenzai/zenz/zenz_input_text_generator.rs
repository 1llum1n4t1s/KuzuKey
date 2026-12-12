//! `Zenz/ZenzInputTextGenerator.swift`

use std::collections::HashMap;

use swift_utils::array_utils::has_prefix;
use swift_utils::{Character, StringUtils, characters};

use super::neural_runtime::NeuralToken;
use super::utf8_strict;
use super::zenz_context::ZenzContext;
use super::zenz_prompt_builder::ZenzPromptBuilder;
use crate::converter_api::convert_request_options::ZenzaiVersionDependentMode;

/// `struct ZenzInputTextGenerator`
pub struct ZenzInputTextGenerator;

impl ZenzInputTextGenerator {
    /// `generate(context:leftSideContext:composingText:count:minLength:maxEntropy:versionDependentConfig:possibleNexts:)`
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "Swift の関数と同じ引数を同じ順で受ける"
    )]
    pub fn generate(
        context: &mut ZenzContext,
        left_side_context: &str,
        composing_text: &str,
        count: isize,
        min_length: isize,
        max_entropy: Option<f32>,
        version_dependent_config: &ZenzaiVersionDependentMode,
        possible_nexts: &[String],
    ) -> String {
        if count <= 0 {
            return String::new();
        }
        let Some(prompt) = ZenzPromptBuilder::input_prediction_prompt(
            left_side_context,
            composing_text,
            version_dependent_config,
        ) else {
            return String::new();
        };
        let allowed_prefixes: Vec<Vec<Character>> = possible_nexts
            .iter()
            .filter(|text| !text.is_empty())
            .map(|text| characters(text))
            .collect();

        let is_allowed_prefix = |candidate: &str| -> bool {
            if allowed_prefixes.is_empty() {
                return true;
            }
            let normalized = characters(&candidate.to_katakana());
            allowed_prefixes
                .iter()
                .any(|allowed| has_prefix(allowed, &normalized))
        };

        let mut prompt_tokens = context.encode(&prompt, true, false);
        let min_length = 1.max(min_length.min(count));
        let vocab_size = context.vocab_size();
        let is_stop_character =
            |character: &Character| matches!(character.as_str(), "、" | "。" | "！" | "？");
        let mut predicted_characters: Vec<Character> = Vec::new();
        let mut predicted_text = String::new();

        for _ in 0..count {
            // INFALLIBLE: プロンプトは BOS を含むので 1 トークン以上ある。
            let start_offset = prompt_tokens.len() - 1;
            let Some(logits) = context.input_prediction_logits(&prompt_tokens, start_offset) else {
                swift_utils::debug!("logits unavailable");
                break;
            };
            let start_index = 0_usize;
            let end_index = vocab_size;
            let mut token_to_penalty_weight: HashMap<NeuralToken, f32> = HashMap::new();
            let prompt_count = prompt_tokens.len();
            for (index, token) in prompt_tokens.iter().enumerate() {
                // 現在位置から遠いほど減衰させる
                *token_to_penalty_weight.entry(*token).or_insert(0.0) +=
                    2.0 / (prompt_count - index) as f32;
            }

            let mut sumexp: f32 = 0.0;
            let mut sumexp_x: f32 = 0.0;
            let mut best_value: f32 = f32::NEG_INFINITY;
            let mut best_character: Option<Character> = None;
            let mut best_next_text = String::new();
            for index in start_index..end_index {
                // INFALLIBLE: 語彙数は Int32 に収まる。
                let token = NeuralToken::try_from(index - start_index).unwrap_or(NeuralToken::MAX);
                let repeat_penalty: f32 =
                    1.0 + token_to_penalty_weight.get(&token).copied().unwrap_or(0.0);
                // INFALLIBLE: `inputPredictionLogits` は語彙数の行を 1 つ返す。範囲外なら Swift も停止する。
                let value = *super::super::super::trap::at_ref(&logits, index) / repeat_penalty;
                let exp_value = value.exp();
                sumexp += exp_value;
                sumexp_x += exp_value * value;
                if value <= best_value {
                    continue;
                }

                let piece = context.token_to_piece(token);
                let Some(valid_character) = utf8_strict(&piece) else {
                    continue;
                };
                let Some(c) = characters(&valid_character).into_iter().next() else {
                    continue;
                };

                let next_text = format!("{predicted_text}{}", c.as_str());
                if !is_allowed_prefix(&next_text) {
                    continue;
                }

                best_value = value;
                best_character = Some(c);
                best_next_text = next_text;
            }

            if let Some(max_entropy) = max_entropy
                && predicted_characters.len() as isize >= min_length
                && sumexp > 0.0
            {
                let entropy = sumexp.ln() - (sumexp_x / sumexp);
                if entropy >= max_entropy {
                    break;
                }
            }

            let Some(best_character) = best_character else {
                break;
            };

            if is_stop_character(&best_character)
                && predicted_characters.len() as isize >= min_length
            {
                break;
            }

            if !is_allowed_prefix(&best_next_text) {
                break;
            }

            let appended_tokens = context.encode(best_character.as_str(), false, false);
            predicted_characters.push(best_character);
            predicted_text = best_next_text;
            if appended_tokens.is_empty() {
                break;
            }
            prompt_tokens.extend(appended_tokens);
        }

        predicted_characters.iter().map(Character::as_str).collect()
    }
}
