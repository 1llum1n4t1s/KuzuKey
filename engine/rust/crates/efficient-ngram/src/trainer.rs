pub const UNSUPPORTED_MESSAGE: &str = "[Error] trainNGramFromFile is unsupported.";

pub const UNSUPPORTED_LOCATION: &str = "EfficientNGram/Trainer.swift:590";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unsupported;

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{UNSUPPORTED_LOCATION}: Fatal error: {UNSUPPORTED_MESSAGE}"
        )
    }
}

impl std::error::Error for Unsupported {}

pub fn train_ngram_from_file(
    _file_path: &str,
    _n: i64,
    _base_file_pattern: &str,
    _output_dir: &str,
    _resume_file_pattern: Option<&str>,
    _min_count: i64,
) -> Result<(), Unsupported> {
    Err(Unsupported)
}
