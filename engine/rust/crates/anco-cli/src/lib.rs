//! `Sources/CliTool` の移植。`anco run`・`session`・`evaluate`・`zenz_evaluate`（wave 3）と、
//! `dict read`・`dict build`・`ngram train`・`ngram inference`、`help`・補完スクリプト・`--experimental-dump-help`（wave 4。ADR-024）。
//!
//! 引数の解析と文言は `ArgumentParser` と同じになるように書いてある。

use std::io::{BufRead, Write};
use std::path::PathBuf;

use kana_kanji_converter_default_dictionary::ResourceBundle;

mod anco;
pub mod argument_parser;
mod dict_build_command;
mod dict_chars;
mod dict_read_command;
mod evaluate_command;
pub mod foundation;
mod help_text;
pub mod json;
mod ngram_command;
mod options;
mod run_command;
mod session_command;
mod swift_sort;
mod zenz_evaluate_command;

/// コマンドを動かすのに要る、実行環境
#[derive(Clone, Debug)]
pub struct Environment {
    /// 標準辞書の資源バンドル（`Dictionary/` と `EmojiDictionary/` を持つフォルダー。ADR-020）
    pub bundle: ResourceBundle,
}

impl Environment {
    #[must_use]
    pub fn new(bundle_directory: impl Into<PathBuf>) -> Self {
        Self {
            bundle: ResourceBundle::at(bundle_directory),
        }
    }

    /// 辞書のフォルダー。バンドルが無ければ誤り（元は `fatalError`。ADR-020）。
    fn dictionary_directory(&self) -> Result<PathBuf, CliError> {
        if !self.bundle.root().is_dir() {
            return Err(CliError::Failure(format!(
                "unable to find the dictionary resource bundle: {}",
                self.bundle.root().display()
            )));
        }
        Ok(self.bundle.dictionary_directory())
    }
}

/// 終わり方
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// この終了コードで終える
    Exit(u8),
    /// 元が停止（`fatalError`・範囲外の添字）するときの、Windows のプロセスの終了コード。標準エラーに理由は出してある。
    /// 呼び出し側はこの値でプロセスを終える（`u8` に収まらない）。
    Crash(i32),
}

/// コマンドが失敗したときの理由
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliError {
    /// `ValidationError`（終了コード 160。使い方を付ける）
    Validation(String),
    /// それ以外の誤り（終了コード 1）
    Failure(String),
    /// 元が停止するところ（標準出力に溜まった分は出ない。標準エラーに出す 1 行を持つ）
    Crash(String),
}

/// 標準入出力
pub struct Io<'a> {
    pub stdin: &'a mut dyn BufRead,
    pub stdout: &'a mut dyn Write,
    pub stderr: &'a mut dyn Write,
}

impl Io<'_> {
    /// `print(_:)`（末尾に改行。改行は `\r\n`）。書けないときは、元の `print` と同じく何もしない。
    fn print(&mut self, text: &str) {
        let _ = self
            .stdout
            .write_all(foundation::crlf(&format!("{text}\n")).as_bytes());
    }

    fn print_error(&mut self, text: &str) {
        let _ = self
            .stderr
            .write_all(foundation::crlf(&format!("{text}\n")).as_bytes());
    }

    fn flush(&mut self) {
        let _ = self.stdout.flush();
        let _ = self.stderr.flush();
    }
}

/// `anco <args>` を動かす（`args` はプログラム名を除く）。
pub fn run(args: &[String], env: &Environment, io: &mut Io<'_>) -> Outcome {
    let outcome = anco::main(args, env, io);
    io.flush();
    outcome
}
