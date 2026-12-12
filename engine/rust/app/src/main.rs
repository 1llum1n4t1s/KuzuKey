//! `anco`: the pure Rust build of the original `anco` CLI (lifted from the front door).
//!
//! Hands the raw arguments to `anco-cli`, prints what it prints and exits with its code.

use std::io::{BufReader, stderr, stdin, stdout};
use std::path::PathBuf;
use std::process::ExitCode;

use anco_cli::{Environment, Io, Outcome};

/// Where the original's dictionary bundle is: `RUST_ANYTHING_DICTIONARY_BUNDLE` if set, else the
/// release build of the original next to this repository (ADR-020 passes the folder in).
fn bundle_directory() -> PathBuf {
    if let Some(path) = std::env::var_os("RUST_ANYTHING_DICTIONARY_BUNDLE") {
        return PathBuf::from(path);
    }
    let root = std::env::var_os("RUST_ANYTHING_REPO")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
        });
    root.join(".build")
        .join("out")
        .join("Products")
        .join("Release-windows-x86_64")
        .join("AzooKeyKanaKanjiConverter_KanaKanjiConverterModuleWithDefaultDictionary.bundle")
}

fn main() -> ExitCode {
    // The original stops on an argument that is not valid Unicode (access violation, ADR-027);
    // here a lone surrogate becomes U+FFFD and the command runs.
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let env = Environment::new(bundle_directory());
    let outcome = {
        let mut input = BufReader::new(stdin().lock());
        let mut out = stdout().lock();
        let mut err = stderr().lock();
        let mut io = Io {
            stdin: &mut input,
            stdout: &mut out,
            stderr: &mut err,
        };
        anco_cli::run(&args, &env, &mut io)
    };
    match outcome {
        Outcome::Exit(code) => ExitCode::from(code),
        // 元が停止するときの終了コードは `ExitCode`（`u8`）に収まらない。出力は `run` の中で flush 済み。
        Outcome::Crash(code) => std::process::exit(code),
    }
}
