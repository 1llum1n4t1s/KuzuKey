//! `Sources/CliTool/Subcommands/ZenzEvaluateCommand.swift`
//!
//! 元の Windows ビルドは Zenzai のトレイトが無効なので、`getModel` は常に `nil` で、入力を読んだ後に
//! `Failed to initialize zenz model` を出して終わる。移植もその挙動だけを持つ。

use crate::argument_parser::ParsedValues;
use crate::evaluate_command::parse_input_file;
use crate::{CliError, Environment, Io};

/// `URL(string:)` が `nil` になる文字列（実測: 空文字列と、閉じていない `[` で始まるもの）
fn url_is_nil(text: &str) -> bool {
    text.is_empty() || (text.starts_with('[') && text.len() > 1 && !text.contains(']'))
}

pub fn run(values: &ParsedValues, env: &Environment, io: &mut Io<'_>) -> Result<(), CliError> {
    parse_input_file(values.string("input_file").unwrap_or_default())?;
    // 元はここで辞書を読む。バンドルが無ければ同じく失敗させる。
    env.dictionary_directory()?;
    if url_is_nil(values.string("zenz").unwrap_or_default()) {
        return Err(CliError::Failure(
            "Fatal error: Unexpectedly found nil while unwrapping an Optional value (--zenz)"
                .to_owned(),
        ));
    }
    io.print("Failed to initialize zenz model");
    Ok(())
}
