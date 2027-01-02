use std::io::{BufReader, stderr, stdin, stdout};
use std::path::PathBuf;
use std::process::ExitCode;

use anco_cli::{Environment, Io, Outcome};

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
        Outcome::Crash(code) => std::process::exit(code),
    }
}
