//! Runs the recorded cases in `../app-cases` against the `anco` binary with trycmd, so CI
//! replays them with nothing but cargo.
//!
//! The cases are copied first and the copy is read the way `rust-anything app replay` reads
//! them (settings in `app-cases/rust-anything.json`):
//! - `stderr = "status-only"`: the `.stderr` files are not compared;
//! - the recorded sandbox path (`.../Temp/[..]/cwd`) becomes trycmd's `[CWD]`;
//! - `unordered` and `across_lines` cases need replay's matching rules and are left to
//!   `rust-anything app replay`.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create dir");
    for entry in fs::read_dir(from).expect("read dir").filter_map(Result::ok) {
        let target = to.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy");
        }
    }
}

#[test]
fn recorded_cases() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app-cases");
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("app-cases");
    if work.exists() {
        fs::remove_dir_all(&work).expect("clear the copy");
    }
    copy_tree(&source, &work);

    let settings: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(work.join("rust-anything.json")).expect("settings"),
    )
    .expect("settings are JSON");
    let status_only = settings["stderr"] == "status-only";
    let mut skipped = HashSet::new();
    for key in ["unordered", "across_lines"] {
        if let Some(map) = settings[key].as_object() {
            skipped.extend(map.keys().cloned());
        }
    }
    let sandbox = regex::Regex::new(r"\b[A-Za-z]:/\S*?/Temp/\[\.\.\]/cwd").expect("pattern");

    let runner = trycmd::TestCases::new();
    let mut cases: Vec<_> = fs::read_dir(&work)
        .expect("copy")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    cases.sort();
    for path in &cases {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        if ext == "stderr" && status_only {
            fs::remove_file(path).expect("drop stderr");
        } else if ext == "stdout" {
            let text = fs::read_to_string(path).expect("stdout");
            fs::write(path, sandbox.replace_all(&text, "[CWD]").as_ref()).expect("rewrite");
        }
    }
    for path in cases {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let is_case = path.extension().is_some_and(|e| e == "toml");
        if is_case && stem != "rust-anything" && !skipped.contains(stem) {
            runner.case(&path);
        }
    }
    runner.run();
}
