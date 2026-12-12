//! `file_system` の挙動テスト。期待値は Swift 6.4.3（Windows）で単独の Foundation プログラムを動かして実測した結果。
//! 実測したのは `FileManager.removeItem`・`copyItem`、`Data.write(to:)`（通常と `.atomic`）、
//! `String.write(to:atomically:)`、`String(contentsOf:encoding: .utf8)`、`String(data:encoding:)`。
//! 読み取り専用はファイルを `attrib +R` にして試した。
#![cfg(windows)]

use kana_kanji_converter::file_system::{
    copy_item, read_to_string_utf8, remove_item, write_atomically, write_data,
};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Work(PathBuf);

impl Work {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("kkc-fs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).map_err(|e| e.to_string()).ok();
        Self(path)
    }
    fn file(&self, name: &str, content: &str, readonly: bool) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, content).map_err(|e| e.to_string()).ok();
        if readonly {
            attrib(&path, true);
        }
        path
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        // 読み取り専用が残っていても消えるように、先に属性を外す。
        let _ = Command::new("attrib")
            .args(["-R", "/S", "/D"])
            .arg(self.0.join("*"))
            .output();
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn attrib(path: &Path, on: bool) {
    let _ = Command::new("attrib")
        .arg(if on { "+R" } else { "-R" })
        .arg(path)
        .output();
}

fn is_readonly(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.permissions().readonly())
}

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

// 実測: removeItem は読み取り専用のファイルも消す（OK、消えている）。
#[test]
fn remove_item_removes_readonly_file() {
    let work = Work::new("rm-file");
    let f = work.file("a.txt", "x", true);
    assert!(remove_item(&f).is_ok());
    assert!(!f.exists());
}

// 実測: 読み取り専用のファイルを含むフォルダーも中身ごと消える。
#[test]
fn remove_item_removes_dir_containing_readonly_file() {
    let work = Work::new("rm-dir");
    let d = work.0.join("d1");
    fs::create_dir_all(&d).map_err(|e| e.to_string()).ok();
    let f = d.join("in.txt");
    fs::write(&f, "x").map_err(|e| e.to_string()).ok();
    attrib(&f, true);
    assert!(remove_item(&d).is_ok());
    assert!(!d.exists());
}

// 実測: 読み取り専用属性のフォルダー（空・中身あり）も消える。
#[test]
fn remove_item_removes_readonly_attribute_dirs() {
    let work = Work::new("rm-rodir");
    let empty = work.0.join("d2");
    fs::create_dir_all(&empty).map_err(|e| e.to_string()).ok();
    attrib(&empty, true);
    assert!(remove_item(&empty).is_ok());
    assert!(!empty.exists());

    let full = work.0.join("d3");
    fs::create_dir_all(&full).map_err(|e| e.to_string()).ok();
    fs::write(full.join("in.txt"), "x")
        .map_err(|e| e.to_string())
        .ok();
    attrib(&full, true);
    assert!(remove_item(&full).is_ok());
    assert!(!full.exists());
}

// 実測: 存在しない対象の removeItem はエラー（NSCocoaErrorDomain Code=4）。
#[test]
fn remove_item_missing_is_error() {
    let work = Work::new("rm-missing");
    let error = remove_item(&work.0.join("nope")).err();
    assert_eq!(error.map(|e| e.kind()), Some(ErrorKind::NotFound));
}

// 実測: copyItem は新しい宛先へコピーでき、元が読み取り専用なら宛先も読み取り専用になる。
#[test]
fn copy_item_keeps_readonly_attribute_of_source() {
    let work = Work::new("cp-new");
    let normal = work.file("s1.txt", "src", false);
    let t1 = work.0.join("t1.txt");
    assert!(copy_item(&normal, &t1).is_ok());
    assert_eq!(text(&t1), "src");
    assert!(!is_readonly(&t1));

    let ro = work.file("s2.txt", "srcro", true);
    let t2 = work.0.join("t2.txt");
    assert!(copy_item(&ro, &t2).is_ok());
    assert_eq!(text(&t2), "srcro");
    assert!(is_readonly(&t2));
}

// 実測: copyItem は宛先が既にあるとエラー（Code=516）。読み取り専用の宛先でも、中身は変わらない。
#[test]
fn copy_item_to_existing_is_error_and_keeps_destination() {
    let work = Work::new("cp-exist");
    let s3 = work.file("s3.txt", "new", false);
    let t3 = work.file("t3.txt", "old", false);
    assert_eq!(
        copy_item(&s3, &t3).err().map(|e| e.kind()),
        Some(ErrorKind::AlreadyExists)
    );
    assert_eq!(text(&t3), "old");

    let s4 = work.file("s4.txt", "new", false);
    let t4 = work.file("t4.txt", "old", true);
    assert_eq!(
        copy_item(&s4, &t4).err().map(|e| e.kind()),
        Some(ErrorKind::AlreadyExists)
    );
    assert_eq!(text(&t4), "old");
}

// 実測: 宛先がフォルダーでも copyItem はエラー（Code=513）。
#[test]
fn copy_item_onto_directory_is_error() {
    let work = Work::new("cp-dir");
    let s = work.file("s7.txt", "a", false);
    let d = work.0.join("d4");
    fs::create_dir_all(&d).map_err(|e| e.to_string()).ok();
    assert!(copy_item(&s, &d).is_err());
}

// 実測: `LearningMemory.overwrite`（`try? removeItem` のあと `copyItem`）は、読み取り専用の宛先でも成功し、
// 宛先は新しい中身になる。属性は元に従い、通常の元なら読み取り専用でなくなる。
#[test]
fn overwrite_pattern_replaces_readonly_destination() {
    let work = Work::new("overwrite");
    let s5 = work.file("s5.txt", "new", false);
    let t5 = work.file("t5.txt", "old", true);
    let _ = remove_item(&t5);
    assert!(copy_item(&s5, &t5).is_ok());
    assert_eq!(text(&t5), "new");
    assert!(!is_readonly(&t5));

    let s6 = work.file("s6.txt", "newro", true);
    let t6 = work.file("t6.txt", "old", false);
    let _ = remove_item(&t6);
    assert!(copy_item(&s6, &t6).is_ok());
    assert_eq!(text(&t6), "newro");
    assert!(is_readonly(&t6));
}

// 実測: `Data.write(to:)`（通常）は読み取り専用のファイルへ書けない（Code=513）。空の `.pause` でも同じ。
#[test]
fn write_data_onto_readonly_is_permission_denied() {
    let work = Work::new("write-ro");
    let w1 = work.file("w1.txt", "old", true);
    assert_eq!(
        write_data(&w1, b"new").err().map(|e| e.kind()),
        Some(ErrorKind::PermissionDenied)
    );
    assert_eq!(text(&w1), "old");

    let pause = work.file("w4.pause", "old", true);
    assert_eq!(
        write_data(&pause, b"").err().map(|e| e.kind()),
        Some(ErrorKind::PermissionDenied)
    );
    assert_eq!(text(&pause), "old");
}

// 実測: 存在しないフォルダーへの書き込みはエラー（Code=4）、フォルダーへの書き込みもエラー（Code=513）。
// 読み取り専用属性のフォルダーの中に新しいファイルは書ける。
#[test]
fn write_data_directory_cases() {
    let work = Work::new("write-dir");
    assert_eq!(
        write_data(&work.0.join("nodir").join("x.txt"), b"x")
            .err()
            .map(|e| e.kind()),
        Some(ErrorKind::NotFound)
    );
    let d = work.0.join("d4");
    fs::create_dir_all(&d).map_err(|e| e.to_string()).ok();
    assert!(write_data(&d, b"x").is_err());

    let ro_dir = work.0.join("d5");
    fs::create_dir_all(&ro_dir).map_err(|e| e.to_string()).ok();
    attrib(&ro_dir, true);
    assert!(write_data(&ro_dir.join("n.txt"), b"x").is_ok());
}

// 実測: `Data.write(to:options: .atomic)` と `String.write(to:atomically:)` は、読み取り専用のファイルへも
// 成功し、結果は新しい中身で読み取り専用でなくなる。
#[test]
fn write_atomically_replaces_readonly_file() {
    let work = Work::new("atomic");
    let w2 = work.file("w2.txt", "old", true);
    assert!(write_atomically(&w2, b"new").is_ok());
    assert_eq!(text(&w2), "new");
    assert!(!is_readonly(&w2));

    let fresh = work.0.join("w5.txt");
    assert!(write_atomically(&fresh, b"fresh").is_ok());
    assert_eq!(text(&fresh), "fresh");
    // 成功した後に一時ファイルが残らない（w2.txt と w5.txt の 2 つだけ）。
    assert_eq!(fs::read_dir(&work.0).map(Iterator::count).ok(), Some(2));
}

fn read_bytes(work: &Work, name: &str, bytes: &[u8]) -> std::io::Result<String> {
    let path = work.0.join(name);
    fs::write(&path, bytes)?;
    read_to_string_utf8(&path)
}

const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

// 実測 `String(contentsOf:encoding: .utf8)`: 先頭の BOM は 1 個取り除く。BOM だけなら空文字列。
// 2 個あれば 1 個残り（EF BB BF 61 62）、途中・末尾の BOM は残る。空ファイルは空文字列。
#[test]
fn read_string_strips_exactly_one_leading_bom() {
    let work = Work::new("bom");
    assert_eq!(
        read_bytes(&work, "plain", b"ab").ok().as_deref(),
        Some("ab")
    );
    assert_eq!(
        read_bytes(&work, "leading", &cat(&[&BOM, b"ab"]))
            .ok()
            .as_deref(),
        Some("ab")
    );
    assert_eq!(read_bytes(&work, "only", &BOM).ok().as_deref(), Some(""));
    assert_eq!(
        read_bytes(&work, "double", &cat(&[&BOM, &BOM, b"ab"]))
            .ok()
            .as_deref(),
        Some("\u{FEFF}ab")
    );
    assert_eq!(
        read_bytes(&work, "mid", &cat(&[b"ab", &BOM, b"ab"]))
            .ok()
            .as_deref(),
        Some("ab\u{FEFF}ab")
    );
    assert_eq!(
        read_bytes(&work, "trailing", &cat(&[b"ab", &BOM]))
            .ok()
            .as_deref(),
        Some("ab\u{FEFF}")
    );
    assert_eq!(read_bytes(&work, "empty", b"").ok().as_deref(), Some(""));
    assert_eq!(
        read_bytes(&work, "lf", &cat(&[&BOM, b"a\nb\r\n"]))
            .ok()
            .as_deref(),
        Some("a\nb\r\n")
    );
}

// 実測: UTF-8 として不正なバイト列（BOM の後ろでも）と UTF-16 の BOM つきは読めずエラー（Code=259）。
#[test]
fn read_string_rejects_invalid_utf8_and_utf16() {
    let work = Work::new("bom-invalid");
    assert!(read_bytes(&work, "invalid", &[0x61, 0xFF, 0x62]).is_err());
    assert!(read_bytes(&work, "leading-invalid", &cat(&[&BOM, &[0xFF]])).is_err());
    assert!(read_bytes(&work, "utf16le", &[0xFF, 0xFE, 0x61, 0x00]).is_err());
    assert!(read_bytes(&work, "utf16be", &[0xFE, 0xFF, 0x00, 0x61]).is_err());
}
