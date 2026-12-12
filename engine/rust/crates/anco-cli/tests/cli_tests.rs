//! `anco` の入口（引数の解析・文言・終了コード・辞書が無いときの扱い）の確認。
//!
//! 期待値は元の `CliTool.exe` の実出力（`app-cases/` の記録と同じ内容）。辞書の中身を使う変換そのものは、
//! `rust-anything app replay` の 577 ケースで確かめている。

use std::io::Cursor;
use std::path::PathBuf;

use anco_cli::{Environment, Io, Outcome};

struct Ran {
    outcome: Outcome,
    stdout: String,
    stderr: String,
}

fn run_with(args: &[&str], stdin: &str, bundle: PathBuf) -> Ran {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let mut input = Cursor::new(stdin.as_bytes().to_vec());
    let mut out = Vec::new();
    let mut err = Vec::new();
    let outcome = anco_cli::run(
        &args,
        &Environment::new(bundle),
        &mut Io {
            stdin: &mut input,
            stdout: &mut out,
            stderr: &mut err,
        },
    );
    Ran {
        outcome,
        stdout: String::from_utf8_lossy(&out).into_owned(),
        stderr: String::from_utf8_lossy(&err).into_owned(),
    }
}

/// 辞書が無い環境で動かす
fn run(args: &[&str]) -> Ran {
    run_with(
        args,
        "",
        std::env::temp_dir().join("anco-cli-no-such-bundle"),
    )
}

#[test]
fn root_help_lists_the_subcommands_with_crlf() {
    let ran = run(&["--help"]);
    assert_eq!(ran.outcome, Outcome::Exit(0));
    assert!(ran.stdout.starts_with("OVERVIEW: "), "{}", ran.stdout);
    assert!(ran.stdout.contains("SUBCOMMANDS:"));
    assert!(ran.stdout.ends_with("\r\n"));
    assert!(!ran.stdout.replace("\r\n", "").contains('\n'));
}

#[test]
fn help_forms_are_the_same_text() {
    let flag = run(&["run", "--help"]).stdout;
    assert_eq!(run(&["help", "run"]).stdout, flag);
    assert_eq!(run(&["run", "-h"]).stdout, flag);
    assert_eq!(run(&["run", "--help-hidden"]).stdout, flag);
    assert_eq!(run(&["help"]).stdout, run(&["-h"]).stdout);
}

#[test]
fn unknown_option_suggests_the_closest_name() {
    let ran = run(&["run", "--top"]);
    assert_eq!(ran.outcome, Outcome::Exit(160));
    assert_eq!(
        ran.stderr,
        "Error: Unknown option '--top'. Did you mean '--top_n'?\r\nUsage: anco run [<options>] [<input>]\r\n  See 'anco run --help' for more information.\r\n"
    );
}

#[test]
fn a_bad_value_shows_the_option_help() {
    let ran = run(&["run", "-n", "abc"]);
    assert_eq!(ran.outcome, Outcome::Exit(160));
    assert!(ran.stderr.starts_with(
        "Error: The value 'abc' is invalid for '-n <top_n>'\r\nHelp:  -n <top_n>  Display top n candidates.\r\n"
    ));
}

#[test]
fn an_extra_value_is_rejected() {
    let ran = run(&["run", "a", "b"]);
    assert_eq!(ran.outcome, Outcome::Exit(160));
    assert!(ran.stderr.starts_with("Error: Unexpected argument 'b'\r\n"));
}

#[test]
fn validation_errors_inside_a_command_use_the_root_usage() {
    let ran = run(&["run", "--zenz_v2"]);
    assert_eq!(ran.outcome, Outcome::Exit(160));
    assert_eq!(
        ran.stderr,
        "Error: zenz version is specified but --zenz weight is not specified\r\nUsage: anco <subcommand>\r\n  See 'anco --help' for more information.\r\n"
    );
}

#[test]
fn a_missing_dictionary_bundle_is_an_error_not_a_crash() {
    let ran = run(&["run", "かんじ"]);
    assert_eq!(ran.outcome, Outcome::Exit(1));
    assert!(
        ran.stderr
            .starts_with("Error: unable to find the dictionary resource bundle")
    );
}

#[test]
fn zenz_evaluate_reports_that_the_model_cannot_start() {
    let dir = std::env::temp_dir().join(format!("anco-cli-test-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let input = dir.join("e.json");
    let _ = std::fs::write(&input, "[]");
    let input_text = input.to_string_lossy().into_owned();
    let ran = run_with(
        &["zenz_evaluate", &input_text, "--zenz", "x.gguf"],
        "",
        dir.clone(),
    );
    assert_eq!(ran.outcome, Outcome::Exit(0));
    assert_eq!(ran.stdout, "Failed to initialize zenz model\r\n");

    let missing = run_with(
        &["zenz_evaluate", &input_text, "--zenz", ""],
        "",
        dir.clone(),
    );
    assert_eq!(missing.outcome, Outcome::Exit(1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn evaluate_reports_a_decoding_error_for_a_missing_key() {
    let dir = std::env::temp_dir().join(format!("anco-cli-test-eval-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let input = dir.join("e.json");
    let _ = std::fs::write(&input, r#"[{"query":"a","answer":["b"]}]"#);
    let input_text = input.to_string_lossy().into_owned();
    let ran = run_with(&["evaluate", &input_text], "", dir.clone());
    assert_eq!(ran.outcome, Outcome::Exit(1));
    assert!(
        ran.stderr.starts_with("Error: DecodingError.keyNotFound: Key 'tag' not found in keyed decoding container. Path: [0]."),
        "{}",
        ran.stderr
    );
    let _ = std::fs::remove_dir_all(&dir);
}
