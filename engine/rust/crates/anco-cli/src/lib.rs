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

#[derive(Clone, Debug)]
pub struct Environment {
    pub bundle: ResourceBundle,
}

impl Environment {
    #[must_use]
    pub fn new(bundle_directory: impl Into<PathBuf>) -> Self {
        Self {
            bundle: ResourceBundle::at(bundle_directory),
        }
    }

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Exit(u8),
    Crash(i32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliError {
    Validation(String),
    Failure(String),
    Crash(String),
}

pub struct Io<'a> {
    pub stdin: &'a mut dyn BufRead,
    pub stdout: &'a mut dyn Write,
    pub stderr: &'a mut dyn Write,
}

impl Io<'_> {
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

pub fn run(args: &[String], env: &Environment, io: &mut Io<'_>) -> Outcome {
    let outcome = anco::main(args, env, io);
    io.flush();
    outcome
}
