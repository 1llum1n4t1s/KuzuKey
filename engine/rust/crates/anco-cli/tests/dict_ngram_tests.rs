//! wave 4: `help`・補完・`--experimental-dump-help`・`dict`・`ngram` の確認。
//!
//! 期待値は元の `CliTool.exe`（Windows ビルド）の実出力。辞書の中身を読む `dict read` の並び順と、`dict build` の
//! 出力ファイルのバイトは、`rust-anything app replay` の記録（`w4-*`）と、元との差分比較で確かめている。

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use anco_cli::{Environment, Io, Outcome};

struct Ran {
    outcome: Outcome,
    stdout: String,
    stderr: String,
}

fn run(args: &[&str]) -> Ran {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let mut input = Cursor::new(Vec::new());
    let mut out = Vec::new();
    let mut err = Vec::new();
    let outcome = anco_cli::run(
        &args,
        &Environment::new(std::env::temp_dir().join("anco-cli-no-such-bundle")),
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

/// テストごとの一時フォルダー（終わりに消す）
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("anco-cli-w4-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap_or_default();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn text(&self) -> String {
        self.0.to_string_lossy().replace('\\', "/")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn every_way_to_ask_for_help_gives_the_same_text() {
    let dict = run(&["dict", "--help"]).stdout;
    assert!(dict.starts_with("OVERVIEW: Show dict information\r\n"));
    for args in [
        &["help", "dict"][..],
        &["dict", "-h"],
        &["dict", "--help-hidden"],
        &["dict"],
        &["help", "dict", "foo"],
        &["help", "dict", "--help"],
    ] {
        assert_eq!(run(args).stdout, dict, "{args:?}");
    }
    // 子の名前が続くと、その子のヘルプ。木の外の名前では、そこで止まる。
    let read = run(&["dict", "read", "--help"]).stdout;
    assert_eq!(run(&["help", "dict", "read"]).stdout, read);
    assert_eq!(run(&["help", "dict", "read", "build"]).stdout, read);
    assert_ne!(run(&["help", "dict", "build"]).stdout, read);
    let flag = run(&["run", "--help"]).stdout;
    for args in [
        &["help", "run"][..],
        &["run", "-h"],
        &["run", "--help-hidden"],
        &["help", "run", "foo"],
    ] {
        assert_eq!(run(args).stdout, flag, "{args:?}");
    }
    assert_eq!(run(&["help"]).stdout, run(&["-h"]).stdout);
    // `help` は、自分のヘルプを持つ。ヘルプのフラグ（`--help`）は無視される。
    assert_eq!(run(&["help", "--help"]).stdout, run(&["-h"]).stdout);
    assert!(
        run(&["help", "help"])
            .stdout
            .contains("anco help [<subcommands> ...]")
    );
}

#[test]
fn leaf_help_ends_with_a_blank_line_and_branch_help_does_not() {
    assert!(
        run(&["ngram", "train", "-h"])
            .stdout
            .ends_with("information.\r\n\r\n")
    );
    assert!(run(&["ngram", "-h"]).stdout.ends_with("detailed help.\r\n"));
}

#[test]
fn an_unknown_word_after_a_branch_command_is_an_error() {
    let ran = run(&["dict", "foo"]);
    assert_eq!(ran.outcome, Outcome::Exit(160));
    assert_eq!(
        ran.stderr,
        "Error: Unexpected argument 'foo'\r\nUsage: anco dict <subcommand>\r\n  See 'anco dict --help' for more information.\r\n"
    );
    // `help` は ルートの子だけ
    let ran = run(&["dict", "help"]);
    assert_eq!(ran.outcome, Outcome::Exit(160));
    let ran = run(&["ngram", "-x"]);
    assert_eq!(ran.outcome, Outcome::Exit(160));
    assert!(
        ran.stderr
            .starts_with("Error: Unknown option '-x'\r\nUsage: anco ngram <subcommand>")
    );
}

#[test]
fn help_has_no_see_line_and_rejects_unknown_options() {
    let ran = run(&["help", "--help-hidden"]);
    assert_eq!(ran.outcome, Outcome::Exit(160));
    assert_eq!(
        ran.stderr,
        "Error: Unknown option '--help-hidden'\r\nUsage: anco help [<subcommands> ...]\r\n"
    );
}

#[test]
fn an_enum_option_lists_the_value_in_the_error() {
    let ran = run(&["dict", "read", "--sort", "foo"]);
    assert_eq!(ran.outcome, Outcome::Exit(160));
    assert!(ran.stderr.starts_with(
        "Error: The value 'foo' is invalid for '--sort <sort>'\r\nHelp:  --sort <sort>  Sort order\r\nUsage: anco dict read "
    ));
}

#[test]
fn completion_scripts_come_from_the_shell_name() {
    let bash = run(&["--generate-completion-script", "bash"]);
    assert_eq!(bash.outcome, Outcome::Exit(0));
    assert!(bash.stdout.starts_with("#!/bin/bash\r\n"));
    assert!(
        run(&["--generate-completion-script=zsh"])
            .stdout
            .starts_with("#compdef anco\r\n")
    );
    // どの位置でも、最後の指定が勝つ
    let last = run(&[
        "dict",
        "--generate-completion-script",
        "bash",
        "--generate-completion-script",
        "zsh",
    ]);
    assert!(last.stdout.starts_with("#compdef anco"));
    // 端末の `--` のあとは、ふつうの値
    assert_eq!(
        run(&["--", "--generate-completion-script", "bash"]).outcome,
        Outcome::Exit(160)
    );
    for args in [
        &["--generate-completion-script"][..],
        &["--generate-completion-script="],
        &["--generate-completion-script", "--help"],
    ] {
        let ran = run(args);
        assert_eq!(ran.outcome, Outcome::Exit(160));
        assert!(
            ran.stderr
                .starts_with("Error: Can't autodetect a supported shell.\r\n"),
            "{args:?}"
        );
    }
    let ran = run(&["--generate-completion-script", "powershell"]);
    assert!(
        ran.stderr
            .starts_with("Error: Can't generate completion scripts for 'powershell'.\r\n")
    );
    assert!(
        ran.stderr
            .contains("    zsh bash fish\r\nUsage: anco <subcommand>")
    );
}

#[test]
fn the_internal_completion_protocol_is_always_an_error() {
    let ran = run(&["---completion", "run"]);
    assert_eq!(ran.outcome, Outcome::Exit(160));
    assert!(ran.stderr.starts_with(
        "Error: Internal error. Invalid state while parsing command-line arguments.\r\n"
    ));
}

#[test]
fn dump_help_follows_the_command_stack() {
    let root = run(&["--experimental-dump-help"]).stdout;
    assert!(root.starts_with("{\r\n"));
    assert!(root.contains("\"commandName\" : \"anco\""));
    let read = run(&["dict", "read", "--experimental-dump-help"]).stdout;
    assert!(read.contains("\"commandName\" : \"read\""));
    // `help` のあとは、何を並べても `help` 自身
    assert_eq!(
        run(&["help", "dict", "--experimental-dump-help"]).stdout,
        run(&["help", "--experimental-dump-help"]).stdout
    );
    // 既定のサブコマンド（`run`）に降りてから見つかったときは `run` のダンプ
    assert_eq!(
        run(&["-n", "3", "--experimental-dump-help"]).stdout,
        run(&["run", "--experimental-dump-help"]).stdout
    );
}

#[test]
fn ngram_train_stops_like_the_original() {
    let ran = run(&["ngram", "train", "corpus.txt"]);
    assert_eq!(ran.outcome, Outcome::Crash(-1_073_741_795));
    // パイプの標準出力に溜まった分は、停止すると出ない
    assert_eq!(ran.stdout, "");
    assert_eq!(
        ran.stderr,
        "EfficientNGram/Trainer.swift:590: Fatal error: [Error] trainNGramFromFile is unsupported.\r\n"
    );
}

#[test]
fn ngram_inference_reports_unsupported_with_a_time() {
    let ran = run(&["ngram", "inference", "lm", "-n", "3"]);
    assert_eq!(ran.outcome, Outcome::Exit(0));
    let lines: Vec<&str> = ran.stdout.split("\r\n").collect();
    assert_eq!(lines.first(), Some(&"Loading LM base: lm"));
    assert_eq!(
        lines.get(1),
        Some(&"\u{1b}[1mGenerated\u{1b}[m: [Error] Unsupported")
    );
    assert!(
        lines.get(2).is_some_and(
            |l| l.starts_with("\u{1b}[1mExecution Time\u{1b}[m: ") && l.ends_with(" ms")
        )
    );
}

#[test]
fn dict_read_without_louds_data_says_so() {
    let dir = TempDir::new("read");
    let ran = run(&["dict", "read", "ア", "-d", &dir.text()]);
    assert_eq!(ran.outcome, Outcome::Exit(0));
    let lines: Vec<&str> = ran.stdout.split("\r\n").collect();
    assert_eq!(
        lines.first(),
        Some(&"\u{1b}[1m=== Summary for target ア ===\u{1b}[m")
    );
    assert_eq!(
        lines.get(1).copied(),
        Some(format!("- directory: {}", dir.text()).as_str())
    );
    assert_eq!(lines.get(3), Some(&"- memory?: false"));
    assert_eq!(lines.get(4), Some(&"- result: LOUDS data was not found"));
    assert!(
        lines
            .get(5)
            .is_some_and(|l| l.starts_with("- time for execute: "))
    );
    assert!(
        run(&["dict", "read", "memory", "-d", &dir.text()])
            .stdout
            .contains("- memory?: true")
    );
}

fn write(dir: &Path, relative: &str, text: &str) {
    let path = dir.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap_or_default();
    }
    fs::write(path, text).unwrap_or_default();
}

fn fixture(dir: &Path, c_override: Option<(usize, &str)>) {
    for i in 0..=1318 {
        let text = match c_override {
            Some((n, text)) if n == i => text.to_owned(),
            _ => format!("{i},-1.5"),
        };
        write(dir, &format!("c/{i}.csv"), &text);
    }
    write(dir, "louds/.placeholder", "");
    write(dir, "cb/.placeholder", "");
    write(dir, "mm.csv", "1,2.5\n3,x");
    write(
        dir,
        "worddict/ア.tsv",
        "ア\tア語\t1\t2\t3\t-4.5\nアイ\t\t10\tx\ty\tz\n",
    );
}

#[test]
fn dict_build_writes_louds_and_cost_files() {
    let dir = TempDir::new("build");
    fixture(dir.path(), None);
    let ran = run(&["dict", "build", "--work_dir", &dir.text(), "-k"]);
    assert_eq!(ran.outcome, Outcome::Exit(0), "{}", ran.stderr);
    let t = dir.text();
    assert_eq!(
        ran.stdout,
        format!(
            "Generates LOUDS files into {t}/louds via unified API...\r\nAdd charID.chid file...\r\nAdds .gitkeep file into {t}/louds...\r\nDone!\r\nGenerates binary files into {t}...\r\nAdds .gitkeep file into {t}...\r\nDone!\r\n"
        )
    );
    // `c/5.csv` = `5,-1.5` → Int32 5 と Float -1.5
    let mut expected = 5_i32.to_le_bytes().to_vec();
    expected.extend_from_slice(&(-1.5_f32).to_le_bytes());
    assert_eq!(
        fs::read(dir.path().join("cb/5.binary")).unwrap_or_default(),
        expected
    );
    // `mm.csv` の `x` は読めないので -30、改行の前後で行が分かれる
    let mm = fs::read(dir.path().join("mm.binary")).unwrap_or_default();
    let (chunks, _) = mm.as_chunks::<4>();
    let floats: Vec<f32> = chunks.iter().copied().map(f32::from_le_bytes).collect();
    assert_eq!(floats, vec![1.0, 2.5, 3.0, -30.0]);
    assert!(dir.path().join("louds/charID.chid").is_file());
    assert!(dir.path().join("louds/.gitkeep").is_file());
    assert!(dir.path().join("c/.gitkeep").is_file());
    assert!(dir.path().join("louds/[30A2].louds").is_file());
    assert!(dir.path().join("louds/[30A2].loudschars2").is_file());
    assert!(dir.path().join("louds/[30A2]0.loudstxt3").is_file());
}

#[test]
fn dict_build_stops_on_a_csv_line_without_a_comma() {
    let dir = TempDir::new("build-stop");
    fixture(dir.path(), Some((7, "abc")));
    let ran = run(&["dict", "build", "--work_dir", &dir.text()]);
    assert_eq!(ran.outcome, Outcome::Crash(-1_073_741_795));
    // 溜まっていた標準出力は出ない
    assert_eq!(ran.stdout, "");
    assert!(ran.stderr.contains("Fatal error"));
    // 停止までに書けたファイルは残る
    assert!(dir.path().join("cb/6.binary").is_file());
    assert!(!dir.path().join("cb/7.binary").exists());
}

#[test]
fn dict_build_reports_a_missing_directory_as_an_error() {
    let dir = TempDir::new("build-missing");
    let ran = run(&["dict", "build", "--work_dir", &dir.text()]);
    assert_eq!(ran.outcome, Outcome::Exit(1));
    assert!(ran.stdout.contains("Add charID.chid file...\r\n"));
    assert!(
        ran.stderr
            .starts_with("Error: Error Domain=NSCocoaErrorDomain Code=4 ")
    );
}
