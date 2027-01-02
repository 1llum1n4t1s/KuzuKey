use crate::tokenizer::ZenzTokenizer;

pub const MOCK_VOCAB_SIZE: usize = 6000;

#[derive(Clone, Copy, Debug, Default)]
pub struct EfficientNGram;

impl EfficientNGram {
    #[must_use]
    pub const fn new(_base_filename: &str, _n: i64, _d: f64, _tokenizer: &ZenzTokenizer) -> Self {
        Self
    }

    #[must_use]
    pub fn bulk_predict(&self, _ids: &[i64]) -> Vec<f64> {
        vec![1.0 / 6000.0; MOCK_VOCAB_SIZE]
    }
}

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
