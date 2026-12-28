//! Foundation のファイル操作と同じ挙動の補助関数（Windows で Swift 6.4.3 を実測して合わせた）。
//!
//! 実測の根拠は `tests/fs_behavior_swift.rs` のコメントに残している。

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// 先頭の BOM（`U+FEFF`）。
const BOM: char = '\u{FEFF}';

/// `String(contentsOf:encoding: .utf8)`: UTF-8 として読む。先頭の BOM は 1 個だけ取り除く
/// （2 個あれば 1 個残る。途中・末尾の BOM は残る）。UTF-8 として不正なら `InvalidData`。
///
/// # Errors
/// ファイルを読めないとき、または UTF-8 として読めないとき。
pub fn read_to_string_utf8(path: &Path) -> io::Result<String> {
    let bytes = fs::read(path)?;
    let string = String::from_utf8(bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(strip_leading_bom(string))
}

thread_local! {
    static READ_FAILURES: Cell<u64> = const { Cell::new(0) };
    static FAILED_PATHS: RefCell<Option<HashSet<PathBuf>>> = const { RefCell::new(None) };
}

/// 読み取りの失敗を数える。無い・中身が違う（読み直しても変わらない）ものは数えない
pub(crate) fn note_read_failure(error: &io::Error) {
    if !matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::InvalidData
    ) {
        READ_FAILURES.set(READ_FAILURES.get().wrapping_add(1));
    }
}

/// 1 回の変換の範囲。この間に [`read`] が読めなかったファイルは、開き直さない
pub(crate) struct ConversionReads {
    outermost: bool,
}

impl ConversionReads {
    pub(crate) fn begin() -> Self {
        let outermost = FAILED_PATHS.with_borrow_mut(|paths| {
            let outermost = paths.is_none();
            paths.get_or_insert_default();
            outermost
        });
        Self { outermost }
    }
}

impl Drop for ConversionReads {
    fn drop(&mut self) {
        if self.outermost {
            FAILED_PATHS.set(None);
        }
    }
}

/// 変換の途中で引く辞書のファイルを読む。失敗は [`note_read_failure`] と同じく数える
pub(crate) fn read(path: &Path) -> io::Result<Vec<u8>> {
    let failed = FAILED_PATHS.with_borrow(|paths| {
        paths
            .as_ref()
            .is_some_and(|paths| !paths.is_empty() && paths.contains(path))
    });
    let result = if failed {
        Err(io::Error::other("unreadable in this conversion"))
    } else {
        fs::read(path)
    };
    result.inspect_err(|error| {
        let before = read_failures();
        note_read_failure(error);
        if before != read_failures() {
            FAILED_PATHS.with_borrow_mut(|paths| {
                if let Some(paths) = paths {
                    paths.insert(path.to_path_buf());
                }
            });
        }
    })
}

/// このスレッドで数えた失敗の数。値を作る前後で違えば、その値は覚えない（ADR-062）
pub(crate) fn read_failures() -> u64 {
    READ_FAILURES.get()
}

/// 起動時に読むファイルの読み込み。無い・中身が違う以外の失敗（ほかのプロセスが掴んでいるなど）は数え、
/// `wait` なら間を空けて読み直す。待つのは 1 つのファイルで最大 0.2 秒（起動時の 6 つで 1.2 秒まで）。
pub(crate) fn retry_read<T>(wait: bool, mut read: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut result = read();
    for milliseconds in [20, 40, 60, 80] {
        match &result {
            Err(error)
                if wait
                    && !matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                    ) => {}
            _ => break,
        }
        std::thread::sleep(std::time::Duration::from_millis(milliseconds));
        result = read();
    }
    result.inspect_err(note_read_failure)
}

/// 先頭の BOM を 1 個だけ取り除く。
#[must_use]
pub fn strip_leading_bom(string: String) -> String {
    match string.strip_prefix(BOM) {
        Some(rest) => rest.to_owned(),
        None => string,
    }
}

/// `FileManager.removeItem(at:)`: ファイルもフォルダー（中身ごと）も消す。読み取り専用属性があっても消す。
/// 存在しなければエラー。
///
/// # Errors
/// 対象が無いとき、または消せないとき。
pub fn remove_item(url: &Path) -> io::Result<()> {
    if fs::symlink_metadata(url)?.is_dir() {
        fs::remove_dir_all(url)
    } else {
        fs::remove_file(url)
    }
}

/// `FileManager.copyItem(at:to:)`（ファイル）: コピー先に何かあれば `AlreadyExists`。
/// コピー元の読み取り専用属性はコピー先へ引き継がれる。
///
/// # Errors
/// コピー先が既にあるとき、またはコピーできないとき。
pub fn copy_item(from_url: &Path, to_url: &Path) -> io::Result<()> {
    if fs::symlink_metadata(to_url).is_ok() {
        return Err(io::Error::from(io::ErrorKind::AlreadyExists));
    }
    fs::copy(from_url, to_url).map(|_| ())
}

/// `Data.write(to:)`: そのまま書く。読み取り専用のファイルへは `PermissionDenied`。
///
/// # Errors
/// 書けないとき。
pub fn write_data(url: &Path, data: &[u8]) -> io::Result<()> {
    fs::write(url, data)
}

/// 書き終えたファイルの中身をディスクへ確定させる（電源断で 0 埋めにならないように）。
///
/// Windows の `FlushFileBuffers` は書き込み権限のあるハンドルが要るので、読み取り専用属性
/// （`copy_item` はコピー元から引き継ぐ）があれば、開く間だけ外して戻す。
///
/// # Errors
/// ファイルを開けないとき、属性を変えられないとき、または確定できないとき。
pub fn sync_file(url: &Path) -> io::Result<()> {
    let open = || fs::OpenOptions::new().write(true).open(url);
    let permissions = fs::metadata(url)?.permissions();
    let file = if permissions.readonly() {
        let mut writable = permissions.clone();
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "Windows の読み取り専用属性を一時的に外すだけで、直後に元へ戻す"
        )]
        writable.set_readonly(false);
        fs::set_permissions(url, writable)?;
        let opened = open();
        fs::set_permissions(url, permissions)?;
        opened?
    } else {
        open()?
    };
    file.sync_all()
}

/// `Data.write(to:options: .atomic)`・`String.write(to:atomically: true, ...)`: 同じフォルダーの一時ファイルに
/// 書いてから置き換える。置き換え先が読み取り専用でも成功し、結果は読み取り専用でなくなる。
///
/// # Errors
/// 書けないとき、または置き換えられないとき。
pub fn write_atomically(url: &Path, data: &[u8]) -> io::Result<()> {
    use std::sync::atomic::AtomicU64;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    write_atomically_with(&RealOps, &COUNTER, url, data)
}

/// `write_atomically` が失敗の分岐をテストで確かめるために差し替える、一時ファイルの作成と置き換え。
trait AtomicOps {
    /// 一時ファイルを新規に作る（既にあれば `AlreadyExists`）。
    fn create_new(&self, path: &Path) -> io::Result<fs::File>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
}

struct RealOps;

impl AtomicOps for RealOps {
    fn create_new(&self, path: &Path) -> io::Result<fs::File> {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }
}

fn write_atomically_with(
    ops: &impl AtomicOps,
    counter: &std::sync::atomic::AtomicU64,
    url: &Path,
    data: &[u8],
) -> io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::Ordering;

    // ファイル名が無いと、Swift の書き込みも失敗する。
    let name = url
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    // 一時ファイル名は一意にする（Foundation も一意の名前を使うので、既存の `<名前>.tmp` を上書き・削除しない）。
    let mut attempts = 0;
    let (temp, mut file) = loop {
        let mut temp_name = name.to_os_string();
        temp_name.push(format!(
            ".{}.{}.tmp",
            std::process::id(),
            counter.fetch_add(1, Ordering::Relaxed)
        ));
        let temp = url.with_file_name(temp_name);
        match ops.create_new(&temp) {
            Ok(file) => break (temp, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && attempts < 16 => {
                attempts += 1;
            }
            Err(error) => return Err(error),
        }
    };
    if let Err(error) = file.write_all(data).and_then(|()| file.flush()) {
        drop(file);
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    drop(file);
    // Windows では、置き換え先が読み取り専用だと `rename` が `PermissionDenied` になる。
    // Foundation は成功する（置き換え先の属性は引き継がない）ので、先に置き換え先を消してからやり直す。
    match ops.rename(&temp, url) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied && url.is_file() => {
            if let Err(error) = remove_item(url) {
                let _ = fs::remove_file(&temp);
                return Err(error);
            }
            // 元のファイルを消したあとの失敗では、新しい中身が残る唯一の場所なので一時ファイルを残す。
            ops.rename(&temp, url)
        }
        Err(error) => {
            let _ = fs::remove_file(&temp);
            Err(error)
        }
    }
}

/// `JSONDecoder` と同じ文字コードの判定（BOM と、BOM が無い UTF-16・UTF-32 の NUL の並び）をして、UTF-8 の JSON の
/// バイト列にする。UTF-8 の BOM は 1 個だけ取り除く（2 個あれば 1 個残り、`serde_json` も Swift も読めない）。
/// `FF FE 00 00` は UTF-32LE の BOM ではなく UTF-16LE の BOM と NUL として読まれる（Swift の実測。読めない）。UTF-16・UTF-32 の端数のバイトは無視する。
///
/// # Errors
/// UTF-16・UTF-32 として不正なとき。
pub fn decode_json_bytes(data: &[u8]) -> Result<Vec<u8>, String> {
    enum Enc {
        Utf8,
        Utf16(bool),
        Utf32(bool),
    }
    // true は little endian
    let (enc, skip) = match data {
        [0, 0, 0xFE, 0xFF, ..] => (Enc::Utf32(false), 4),
        [0xFF, 0xFE, ..] => (Enc::Utf16(true), 2),
        [0xFE, 0xFF, ..] => (Enc::Utf16(false), 2),
        [0xEF, 0xBB, 0xBF, ..] => (Enc::Utf8, 3),
        [0, 0, 0, x, ..] if *x != 0 => (Enc::Utf32(false), 0),
        [x, 0, 0, 0, ..] if *x != 0 => (Enc::Utf32(true), 0),
        [0, x, ..] if *x != 0 => (Enc::Utf16(false), 0),
        [x, 0, ..] if *x != 0 => (Enc::Utf16(true), 0),
        _ => (Enc::Utf8, 0),
    };
    let body = data.get(skip..).unwrap_or_default();
    match enc {
        Enc::Utf8 => Ok(body.to_vec()),
        Enc::Utf16(little) => {
            // 端数のバイトは無視される（Swift の実測）。
            let (pairs, _) = body.as_chunks::<2>();
            let units: Vec<u16> = pairs
                .iter()
                .map(|pair| {
                    if little {
                        u16::from_le_bytes(*pair)
                    } else {
                        u16::from_be_bytes(*pair)
                    }
                })
                .collect();
            String::from_utf16(&units)
                .map(String::into_bytes)
                .map_err(|e| e.to_string())
        }
        Enc::Utf32(little) => {
            // 端数のバイトは無視される（Swift の実測）。
            let mut out = String::new();
            let (quads, _) = body.as_chunks::<4>();
            for bytes in quads {
                let v = if little {
                    u32::from_le_bytes(*bytes)
                } else {
                    u32::from_be_bytes(*bytes)
                };
                out.push(char::from_u32(v).ok_or_else(|| "invalid UTF-32".to_owned())?);
            }
            Ok(out.into_bytes())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::atomic::AtomicU64;

    struct Dir(std::path::PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("KuzuKeyFs-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            assert!(fs::create_dir_all(&dir).is_ok());
            Self(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// 最初の `collisions` 回は `AlreadyExists` を返し、試した名前を記録する。
    struct Collide {
        collisions: usize,
        tried: RefCell<Vec<String>>,
    }

    impl AtomicOps for Collide {
        fn create_new(&self, path: &Path) -> io::Result<fs::File> {
            let mut tried = self.tried.borrow_mut();
            tried.push(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            );
            if tried.len() <= self.collisions {
                return Err(io::Error::from(io::ErrorKind::AlreadyExists));
            }
            RealOps.create_new(path)
        }

        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            RealOps.rename(from, to)
        }
    }

    /// `x.txt.<pid>.<連番>.tmp` の連番。
    fn sequence(name: &str) -> Option<u64> {
        name.strip_suffix(".tmp")?.rsplit('.').next()?.parse().ok()
    }

    #[test]
    fn temp_name_collision_retries_with_next_sequence() {
        let dir = Dir::new("collide");
        let url = dir.0.join("x.txt");
        let ops = Collide {
            collisions: 3,
            tried: RefCell::new(Vec::new()),
        };
        assert!(write_atomically_with(&ops, &AtomicU64::new(0), &url, b"new").is_ok());
        let tried = ops.tried.borrow();
        assert_eq!(tried.len(), 4);
        let seq: Vec<_> = tried.iter().filter_map(|n| sequence(n)).collect();
        assert_eq!(seq.len(), 4);
        for pair in seq.windows(2) {
            assert_eq!(pair[1], pair[0] + 1);
        }
        assert_eq!(fs::read(&url).ok().as_deref(), Some(b"new".as_slice()));
        // 一時ファイルは残らない。
        assert_eq!(fs::read_dir(&dir.0).map(Iterator::count).ok(), Some(1));
    }

    #[test]
    fn temp_name_collision_gives_up_after_16_retries() {
        let dir = Dir::new("giveup");
        let url = dir.0.join("x.txt");
        let ops = Collide {
            collisions: usize::MAX,
            tried: RefCell::new(Vec::new()),
        };
        let error = write_atomically_with(&ops, &AtomicU64::new(0), &url, b"new").err();
        assert_eq!(error.map(|e| e.kind()), Some(io::ErrorKind::AlreadyExists));
        assert_eq!(ops.tried.borrow().len(), 17);
        assert_eq!(fs::read_dir(&dir.0).map(Iterator::count).ok(), Some(0));
    }

    /// `rename` が 1 回目は `PermissionDenied`、以後は別のエラーで失敗する。
    struct RenameFails {
        calls: RefCell<usize>,
    }

    impl AtomicOps for RenameFails {
        fn create_new(&self, path: &Path) -> io::Result<fs::File> {
            RealOps.create_new(path)
        }

        fn rename(&self, _from: &Path, _to: &Path) -> io::Result<()> {
            let mut calls = self.calls.borrow_mut();
            *calls += 1;
            Err(io::Error::from(if *calls == 1 {
                io::ErrorKind::PermissionDenied
            } else {
                io::ErrorKind::Other
            }))
        }
    }

    #[test]
    fn temp_file_is_kept_when_rename_fails_after_removing_original() {
        let dir = Dir::new("keep");
        let url = dir.0.join("x.txt");
        assert!(fs::write(&url, b"old").is_ok());
        let ops = RenameFails {
            calls: RefCell::new(0),
        };
        let error = write_atomically_with(&ops, &AtomicU64::new(0), &url, b"new").err();
        assert_eq!(error.map(|e| e.kind()), Some(io::ErrorKind::Other));
        assert_eq!(*ops.calls.borrow(), 2);
        // 元のファイルは消え、新しい中身が一時ファイルに残る。
        assert!(!url.exists());
        let names: Vec<_> = fs::read_dir(&dir.0)
            .map(|d| d.filter_map(Result::ok).map(|e| e.path()).collect())
            .unwrap_or_default();
        assert_eq!(names.len(), 1);
        let kept = names.first().map(|p| fs::read(p).ok());
        assert_eq!(kept, Some(Some(b"new".to_vec())));
    }
}
