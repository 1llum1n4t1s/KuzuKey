//! `Trainer.swift` の `#else`（`SwiftyMarisa && Zenzai` が無いビルド）側。
//!
//! 元は `#if canImport(SwiftyMarisa) && Zenzai` の中に本物の `trainNGram`・`trainNGramFromFile`・`readLinesFromFile` があり、
//! それ以外（Windows を含む）では `trainNGramFromFile` だけが `fatalError` する。Windows の元では前者 2 つは
//! コンパイルされず存在しないので、ここにも書かない（ADR-011）。

/// `fatalError("[Error] trainNGramFromFile is unsupported.")` の理由
pub const UNSUPPORTED_MESSAGE: &str = "[Error] trainNGramFromFile is unsupported.";

/// 元の `fatalError` が出す場所（`Trainer.swift:590`）
pub const UNSUPPORTED_LOCATION: &str = "EfficientNGram/Trainer.swift:590";

/// 元で停止（`fatalError`）する呼び出しを、誤りとして返す。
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

/// `trainNGramFromFile(filePath:n:baseFilePattern:outputDir:resumeFilePattern:minCount:)`（Mock）。
/// 引数は使わず、常に停止（`fatalError`）する。
///
/// # Errors
/// 常に [`Unsupported`]（元は `fatalError`）。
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn always_unsupported() {
        assert_eq!(
            train_ngram_from_file("a", 5, "lm", "./", None, 1),
            Err(Unsupported)
        );
        assert_eq!(
            Unsupported.to_string(),
            "EfficientNGram/Trainer.swift:590: Fatal error: [Error] trainNGramFromFile is unsupported."
        );
    }
}
