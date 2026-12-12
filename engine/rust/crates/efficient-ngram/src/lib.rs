//! Rust port of `Sources/EfficientNGram`。
//!
//! - [`tokenizer`]: `Tokenizer.swift`（`ZenzTokenizer`）と同梱の `tokenizer/` データ。
//! - [`inference`]: `Inference.swift`。Windows では元と同じく、確率が全部 1/6000 のダミー（ADR-011）。
//! - [`trainer`]: `Trainer.swift`。Windows の元では `trainNGramFromFile` が停止するだけのダミー（ADR-011・ADR-024）。
//!   本物の `trainNGram`・`readLinesFromFile` は Windows の元にコンパイルされないので、書かない。

pub mod inference;
pub mod tokenizer;
pub mod trainer;

pub use inference::{EfficientNGram, generate_text};
pub use tokenizer::{TokenizerError, ZenzTokenizer};
pub use trainer::{Unsupported, train_ngram_from_file};
