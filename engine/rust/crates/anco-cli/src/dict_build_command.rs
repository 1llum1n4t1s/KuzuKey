//! `Sources/CliTool/Subcommands/DictCommands/BuildCommand.swift`（`anco dict build`）。
//!
//! 作業フォルダーの `worddict/*.tsv` から LOUDS を、`c/*.csv` と `mm.csv` からコストのバイナリを作る。
//! `-v/--verbose` は元でも何もしない。

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use kana_kanji_converter::PValue;
use kana_kanji_converter::dictionary_management::data_structure::DictionaryBuilder;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use kana_kanji_converter::file_system::{read_to_string_utf8, remove_item, write_atomically};
use swift_utils::float_parse::swift_float;
use swift_utils::{Character, characters};

use crate::argument_parser::ParsedValues;
use crate::dict_chars::CHARS;
use crate::foundation::{
    FileOperation, absolute_path, cocoa_error_description, file_url_description,
};
use crate::{CliError, Environment, Io};

/// この文字を含む単語は飛ばす
const SKIP_CHARACTERS: [&str; 4] = ["ヷ", "ヸ", "　", "\0"];

/// 読み込むコスト表の数（`0...1318`）
const COST_FILE_COUNT: i64 = 1319;

/// 元の出力は、パイプでは終了時まで溜まる。クラッシュ（`CliError::Crash`）したときは出ないので、最後にまとめて出す。
struct Log(Vec<String>);

impl Log {
    fn line(&mut self, text: impl Into<String>) {
        self.0.push(text.into());
    }

    fn flush(self, io: &mut Io<'_>) {
        for line in self.0 {
            io.print(&line);
        }
    }
}

pub fn run(values: &ParsedValues, _env: &Environment, io: &mut Io<'_>) -> Result<(), CliError> {
    let work = values.string("work_dir").unwrap_or("").to_owned();
    let mut log = Log(Vec::new());
    let result = build(
        &work,
        values.flag("gitkeep"),
        values.flag("clean"),
        &mut log,
    );
    if !matches!(result, Err(CliError::Crash(_))) {
        log.flush(io);
    }
    result
}

/// `URL(...).path` に `/name` をつなぐ
fn child_path(base: &str, name: &str) -> String {
    format!("{}/{name}", base.trim_end_matches('/'))
}

/// 書き込みの失敗（`Data.write(to:options:.atomic)` の `NSError`）
fn write_error(error: &io::Error, work: &str, relative: &str) -> CliError {
    let path = child_path(&absolute_path(work), relative);
    if matches!(error.raw_os_error(), Some(2 | 3)) {
        let url = if work.is_empty() || work == "." || work == "./" {
            format!("./{relative} -- {}", base_of(&file_url_description("")))
        } else {
            format!("file:///{}", path.trim_start_matches('/'))
        };
        return CliError::Failure(format!(
            "Error Domain=NSCocoaErrorDomain Code=4 \"The file doesn’t exist.\"UserInfo={{NSUnderlyingError=Error Domain=NSPOSIXErrorDomain Code=2 \"No such file or directory\", NSURL={url}, NSFilePath={path}, NSUserStringVariant=[\"Folder\"]}}"
        ));
    }
    CliError::Failure(cocoa_error_description(
        error,
        FileOperation::Write,
        &path,
        false,
    ))
}

/// `<相対> -- file:///...` の `file:///...` 側
fn base_of(description: &str) -> String {
    description
        .split_once(" -- ")
        .map_or_else(|| description.to_owned(), |(_, base)| base.to_owned())
}

fn read_error(error: &io::Error, path: &str) -> CliError {
    CliError::Failure(cocoa_error_description(
        error,
        FileOperation::Read,
        path,
        false,
    ))
}

/// `contentsOfDirectory(at:)` の失敗
fn list_error(error: &io::Error, path: &str) -> CliError {
    if matches!(error.raw_os_error(), Some(2 | 3)) {
        return CliError::Failure(
            "Error Domain=NSCocoaErrorDomain Code=260 \"The file doesn’t exist.\"UserInfo={NSUnderlyingError=Error Domain=org.swift.Foundation.WindowsError Code=3 \"(null)\"}"
                .to_owned(),
        );
    }
    read_error(error, path)
}

/// `CharacterSet.newlines` で分ける（`components(separatedBy:)`。区切りの文字ごとに分かれるので、`\r\n` は空を挟む）
fn split_newlines(text: &str) -> Vec<&str> {
    text.split(|c: char| {
        matches!(
            c,
            '\u{0A}' | '\u{0B}' | '\u{0C}' | '\u{0D}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    })
    .collect()
}

/// 削除（`removeItem(at:)`）の失敗
fn remove_error(error: &io::Error, path: &str) -> CliError {
    CliError::Failure(cocoa_error_description(
        error,
        FileOperation::Write,
        path,
        false,
    ))
}

fn clean_directory(directory: &Path, shown: &str) -> Result<(), CliError> {
    let entries = std::fs::read_dir(directory).map_err(|e| list_error(&e, shown))?;
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| list_error(&e, shown))?;
        paths.push(entry.path());
    }
    for path in paths {
        remove_item(&path).map_err(|e| remove_error(&e, &path.to_string_lossy()))?;
    }
    Ok(())
}

fn parse_int(text: &str) -> Option<i64> {
    text.parse::<i64>().ok()
}

fn is_skipped(ruby: &str) -> bool {
    // `Set<Character>` の比較は正規等価（スキップ文字はどれも NFC の 1 スカラー）
    characters(ruby)
        .iter()
        .any(|c| SKIP_CHARACTERS.contains(&c.nfc().as_ref()))
}

/// `Dict.Build.run()`
fn build(work: &str, gitkeep: bool, clean: bool, log: &mut Log) -> Result<(), CliError> {
    let work_shown = absolute_path(work);
    let source_dir = Path::new(work).join("worddict");
    let target_dir = Path::new(work).join("louds");
    let target_shown = child_path(&work_shown, "louds");
    if clean {
        log.line(format!("Cleans target directory {target_shown}..."));
        clean_directory(&target_dir, &target_shown)?;
        log.line("Done!");
    }
    log.line(format!(
        "Generates LOUDS files into {target_shown} via unified API..."
    ));
    let mut entries: Vec<DicdataElement> = Vec::new();
    for target in target_chars() {
        // ASCII英字は大小文字を区別しないファイルシステムでも衝突しない名前を使う。
        let filename =
            if target.chars().count() == 1 && target.chars().all(|c| c.is_ascii_alphabetic()) {
                DictionaryBuilder::escaped_identifier(&target)
            } else {
                target.clone()
            };
        let source = source_dir.join(format!("{filename}.tsv"));
        if !source.exists() {
            continue;
        }
        let text =
            read_to_string_utf8(&source).map_err(|e| read_error(&e, &source.to_string_lossy()))?;
        for line in split_newlines(&text) {
            if line.is_empty() {
                continue;
            }
            let items: Vec<&str> = line.split('\t').collect();
            let [ruby, word, lcid, rcid, mid, score] = items.as_slice() else {
                continue;
            };
            if is_skipped(ruby) {
                continue;
            }
            let word = if word.is_empty() { ruby } else { word };
            let lcid = parse_int(lcid).unwrap_or(0);
            let rcid = parse_int(rcid).unwrap_or(lcid);
            let mid = parse_int(mid).unwrap_or(0);
            let score: PValue = swift_float(score).unwrap_or(-30.0);
            entries.push(DicdataElement::new(
                (*word).to_owned(),
                (*ruby).to_owned(),
                lcid,
                rcid,
                mid,
                score,
                0.0,
                DicdataElementMetadata::EMPTY,
            ));
        }
    }
    let char2u8 = char_map();
    // 辞書の書き出しは、元が停止する入力（値が範囲外など）で panic する。元と同じく停止として扱う。
    let exported = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        DictionaryBuilder::export_dictionary(&entries, &target_dir, "", true, &char2u8, None)
    }))
    .map_err(|_| CliError::Crash("Fatal error: dictionary export stopped".to_owned()))?;
    exported.map_err(|e| write_error(&e, work, "louds"))?;
    log.line("Add charID.chid file...");
    write_atomically(&target_dir.join("charID.chid"), CHARS.concat().as_bytes())
        .map_err(|e| write_error(&e, work, "louds/charID.chid"))?;
    if gitkeep {
        log.line(format!("Adds .gitkeep file into {target_shown}..."));
        write_atomically(&target_dir.join(".gitkeep"), b"")
            .map_err(|e| write_error(&e, work, "louds/.gitkeep"))?;
    }
    log.line("Done!");

    if clean {
        let cb_shown = child_path(&work_shown, "cb");
        log.line(format!("Cleans target directory {cb_shown}..."));
        clean_directory(&Path::new(work).join("cb"), &cb_shown)?;
        let mm = Path::new(work).join("mm.binary");
        remove_item(&mm).map_err(|e| remove_error(&e, &mm.to_string_lossy()))?;
        log.line("Done!");
    }
    log.line(format!("Generates binary files into {work_shown}..."));
    build_costs(work)?;
    if gitkeep {
        log.line(format!("Adds .gitkeep file into {work_shown}..."));
        write_atomically(&Path::new(work).join("c").join(".gitkeep"), b"")
            .map_err(|e| write_error(&e, work, "c/.gitkeep"))?;
    }
    log.line("Done!");
    Ok(())
}

/// `char2UInt8` で飛ばす文字を除き、ID の順に並べた文字
fn target_chars() -> Vec<String> {
    CHARS
        .iter()
        .filter(|c| !SKIP_CHARACTERS.contains(c))
        .map(|c| (*c).to_owned())
        .collect()
}

fn char_map() -> HashMap<Character, u8> {
    DictionaryBuilder::char_id_map(&CHARS.concat())
}

/// `CostBuilder.build()`
fn build_costs(work: &str) -> Result<(), CliError> {
    for cid in 0..COST_FILE_COUNT {
        build_if_c(work, cid)?;
    }
    build_mm(work)
}

fn build_if_c(work: &str, cid: i64) -> Result<(), CliError> {
    let source = Path::new(work).join("c").join(format!("{cid}.csv"));
    let target = Path::new(work).join("cb").join(format!("{cid}.binary"));
    let text =
        read_to_string_utf8(&source).map_err(|e| read_error(&e, &source.to_string_lossy()))?;
    let mut data: Vec<u8> = Vec::new();
    for line in split_newlines(&text) {
        let components: Vec<&str> = line.split(',').collect();
        let (Some(first), Some(second)) = (components.first(), components.get(1)) else {
            // 元は `components[1]` の範囲外で停止する（行にカンマが無い）。
            return Err(CliError::Crash(
                "Fatal error: Index out of range".to_owned(),
            ));
        };
        let int = first.parse::<i32>().unwrap_or(-1);
        let float = swift_float(second).unwrap_or(-30.0);
        data.extend_from_slice(&int.to_le_bytes());
        data.extend_from_slice(&float.to_le_bytes());
    }
    write_atomically(&target, &data).map_err(|e| write_error(&e, work, &format!("cb/{cid}.binary")))
}

fn build_mm(work: &str) -> Result<(), CliError> {
    let source = Path::new(work).join("mm.csv");
    let target = Path::new(work).join("mm.binary");
    let text =
        read_to_string_utf8(&source).map_err(|e| read_error(&e, &source.to_string_lossy()))?;
    let mut data: Vec<u8> = Vec::new();
    for line in split_newlines(&text) {
        for item in line.split(',') {
            let value: f32 = swift_float(item).unwrap_or(-30.0);
            data.extend_from_slice(&value.to_le_bytes());
        }
    }
    write_atomically(&target, &data).map_err(|e| write_error(&e, work, "mm.binary"))
}
