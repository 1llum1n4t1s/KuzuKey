//! `Inference.swift` の `#else`（Mock Implementation）側。
//!
//! 元は `#if canImport(SwiftyMarisa)` の本物の実装と、それ以外（Windows を含む）のダミーに分かれる。
//! 移植の対象は Windows なので、ダミーだけを写す（ADR-011）。本物の marisa 実装は書かない。

use crate::tokenizer::ZenzTokenizer;

/// ダミーが返す確率の個数と、その逆数（元は `6000` の直書き。FIXME が付いている）。
pub const MOCK_VOCAB_SIZE: usize = 6000;

/// `struct EfficientNGram`（Mock）
#[derive(Clone, Copy, Debug, Default)]
pub struct EfficientNGram;

impl EfficientNGram {
    /// `init(baseFilename:n:d:tokenizer:)`。引数はどれも使わない。
    #[must_use]
    pub const fn new(_base_filename: &str, _n: i64, _d: f64, _tokenizer: &ZenzTokenizer) -> Self {
        Self
    }

    /// `bulkPredict(_:)`: どの入力でも、全部の語が確率 1/6000。
    #[must_use]
    pub fn bulk_predict(&self, _ids: &[i64]) -> Vec<f64> {
        // MOCK_VOCAB_SIZE は 6000 で、f64 に正確に変換できる。
        vec![1.0 / 6000.0; MOCK_VOCAB_SIZE]
    }
}

/// `generateText(inputText:mixAlpha:lmBase:lmPerson:tokenizer:maxCount:)`（Mock）。常に `"[Error] Unsupported"`。
#[must_use]
pub fn generate_text(
    _input_text: &str,
    _mix_alpha: f64,
    _lm_base: &EfficientNGram,
    _lm_person: &EfficientNGram,
    _tokenizer: &ZenzTokenizer,
    _max_count: i64,
) -> String {
    "[Error] Unsupported".to_string()
}
