//! `Sources/CliTool/Subcommands/NGramCommands/`（`anco ngram train`・`anco ngram inference`）。
//!
//! Windows の元は `SwiftyMarisa` と `Zenzai` が無いビルドで、`train` は `fatalError` で停止し、`inference` は
//! ダミーの `"[Error] Unsupported"` を出すだけ（ADR-011）。その挙動をそのまま移す。

use std::time::Instant;

use efficient_ngram::{EfficientNGram, ZenzTokenizer, generate_text, train_ngram_from_file};
use swift_utils::number_description::double_description;

use crate::argument_parser::ParsedValues;
use crate::foundation::bold;
use crate::{CliError, Environment, Io};

/// `anco ngram train`
pub fn run_train(
    values: &ParsedValues,
    _env: &Environment,
    _io: &mut Io<'_>,
) -> Result<(), CliError> {
    // 元は先に `print("Saving for ...")` するが、停止（`fatalError`）すると、パイプの標準出力に溜まった分は出ない。
    let target = values.string("target").unwrap_or("");
    let output_dir = values.string("output_dir").unwrap_or("./");
    train_ngram_from_file(
        target,
        values.int("n").unwrap_or(5),
        "lm",
        output_dir,
        values.string("resume"),
        values.int("min_count").unwrap_or(1),
    )
    .map_err(|stopped| CliError::Crash(stopped.to_string()))
}

/// `anco ngram inference`
pub fn run_inference(
    values: &ParsedValues,
    _env: &Environment,
    io: &mut Io<'_>,
) -> Result<(), CliError> {
    let lm_pattern = values.string("lm_pattern").unwrap_or("");
    let n = values.int("n").unwrap_or(5);
    let alpha = values.double("alpha").unwrap_or(0.5);
    let prompt = values.string("prompt").unwrap_or("これは");
    let length = values.int("length").unwrap_or(100);
    io.print(&format!("Loading LM base: {lm_pattern}"));
    let tokenizer = ZenzTokenizer::new(true)
        .map_err(|error| CliError::Crash(format!("Fatal error: {error}")))?;
    let lm_base = EfficientNGram::new(lm_pattern, n, 0.75, &tokenizer);
    let lm_person = match values.string("another_lm") {
        Some(another) => EfficientNGram::new(another, n, 0.75, &tokenizer),
        None => lm_base,
    };
    let start = Instant::now();
    let generated = generate_text(prompt, alpha, &lm_base, &lm_person, &tokenizer, length);
    let milliseconds = start.elapsed().as_secs_f64() * 1000.0;
    io.print(&format!("{}: {generated}", bold("Generated")));
    io.print(&format!(
        "{}: {} ms",
        bold("Execution Time"),
        double_description(milliseconds)
    ));
    Ok(())
}
