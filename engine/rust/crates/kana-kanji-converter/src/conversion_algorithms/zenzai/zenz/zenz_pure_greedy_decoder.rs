//! `Zenz/ZenzPureGreedyDecoder.swift`

use super::zenz_context::ZenzContext;

/// `struct ZenzPureGreedyDecoder`
pub struct ZenzPureGreedyDecoder;

impl ZenzPureGreedyDecoder {
    /// `decode(context:leftSideContext:maxCount:)`（`maxCount` の既定は `Int.max`）
    #[must_use]
    pub fn decode(context: &mut ZenzContext, left_side_context: &str, max_count: isize) -> String {
        let mut prompt_tokens = context.encode_raw(left_side_context, false, false);
        let initial_count = prompt_tokens.len();
        let vocab_size = context.vocab_size();
        let eos_token = context.eos_token();
        while isize::try_from(prompt_tokens.len() - initial_count)
            .is_ok_and(|count| count < max_count)
        {
            // INFALLIBLE: Swift は空のプロンプトで `startOffset` が -1 になり、`logits` の添字で停止する。
            // ここでは同じ条件（トークンが 0 個）で停止させる。
            let Some(start_offset) = prompt_tokens.len().checked_sub(1) else {
                return String::new();
            };
            let Some(logits) = context.evaluation_logits(&prompt_tokens, start_offset) else {
                swift_utils::debug!("logits unavailable");
                return String::new();
            };
            let start_index = 0_usize;
            let end_index = vocab_size;
            let mut max_token = eos_token;
            let mut max_value = f32::NEG_INFINITY;
            for index in start_index..end_index {
                // INFALLIBLE: 語彙数は Int32 に収まる。
                let token = i32::try_from(index - start_index).unwrap_or(i32::MAX);
                // INFALLIBLE: `evaluationLogits` は語彙数の行を 1 つ返す。範囲外なら Swift も停止する。
                let value = *super::super::super::trap::at_ref(&logits, index);
                if max_value < value {
                    max_token = token;
                    max_value = value;
                }
            }
            if max_token == eos_token {
                break;
            }
            prompt_tokens.push(max_token);
        }
        context.decode_tokens(prompt_tokens.get(initial_count..).unwrap_or_default())
    }
}
