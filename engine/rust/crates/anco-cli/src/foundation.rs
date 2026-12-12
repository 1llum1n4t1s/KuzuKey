//! Swift の Foundation（Windows）が anco の出力に出す文字列の再現。
//!
//! `URL` の `description`・`NSError` の `description`・`UUID().uuidString`・`print` の改行（CRT のテキストモードで
//! `\n` が `\r\n` になる）。値は実際の `CliTool.exe` の出力で確かめた。

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};

/// `print` が書き出す形（`\n` を `\r\n` にする）
#[must_use]
pub fn crlf(text: &str) -> String {
    text.replace('\n', "\r\n")
}

/// `"\(bold: text)"`（`DefaultStringInterpolation+CommandLineUtils`）
#[must_use]
pub fn bold(text: &str) -> String {
    format!("\u{1B}[1m{text}\u{1B}[m")
}

fn is_unreserved_or_allowed(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'-' | b'.'
                | b'_'
                | b'~'
                | b'!'
                | b'$'
                | b'&'
                | b'\''
                | b'('
                | b')'
                | b'*'
                | b'+'
                | b','
                | b';'
                | b'='
                | b':'
                | b'@'
                | b'/'
        )
}

/// URL のパスとして必要な `%` エンコード
#[must_use]
pub fn percent_encode_path(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if is_unreserved_or_allowed(byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn forward_slashes(path: &str) -> String {
    path.replace('\\', "/")
}

/// 作業フォルダー（`/` 区切り）
fn current_directory() -> String {
    std::env::current_dir()
        .map(|dir| forward_slashes(&dir.to_string_lossy()))
        .unwrap_or_default()
}

fn is_absolute_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with('/')
        || path.starts_with('\\')
        || (bytes.len() >= 2
            && bytes.first().is_some_and(u8::is_ascii_alphabetic)
            && bytes.get(1) == Some(&b':'))
}

/// `URL(fileURLWithPath: path).path`（絶対パス・`/` 区切り）
#[must_use]
pub fn absolute_path(path: &str) -> String {
    let path = forward_slashes(path);
    if is_absolute_path(&path) {
        return path;
    }
    let cwd = current_directory();
    let trimmed = path.strip_prefix("./").unwrap_or(&path);
    if trimmed.is_empty() || trimmed == "." {
        cwd
    } else {
        format!("{}/{trimmed}", cwd.trim_end_matches('/'))
    }
}

/// `URL(fileURLWithPath: path)` の `description`
///
/// 相対パスは `<相対> -- file:///<作業フォルダー>/` の形になる。存在するフォルダーには末尾の `/` が付く。
#[must_use]
pub fn file_url_description(path: &str) -> String {
    let path = forward_slashes(path);
    let is_dir = !path.is_empty() && Path::new(&path).is_dir();
    if is_absolute_path(&path) {
        let mut text = path.clone();
        if is_dir && !text.ends_with('/') {
            text.push('/');
        }
        let text = text.trim_start_matches('/');
        return format!("file:///{}", percent_encode_path(text));
    }
    let mut relative = if path.is_empty() {
        "./".to_owned()
    } else {
        path
    };
    if is_dir && !relative.ends_with('/') {
        relative.push('/');
    }
    let mut base = current_directory();
    if !base.ends_with('/') {
        base.push('/');
    }
    format!(
        "{} -- file:///{}",
        percent_encode_path(&relative),
        percent_encode_path(&base)
    )
}

/// `UUID().uuidString`（大文字）
#[must_use]
pub fn uuid_string() -> String {
    let mut bytes = [0u8; 16];
    for chunk in bytes.chunks_mut(8) {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        hasher.write_u32(std::process::id());
        for (slot, value) in chunk.iter_mut().zip(hasher.finish().to_le_bytes()) {
            *slot = value;
        }
    }
    if let Some(byte) = bytes.get_mut(6) {
        *byte = (*byte & 0x0F) | 0x40;
    }
    if let Some(byte) = bytes.get_mut(8) {
        *byte = (*byte & 0x3F) | 0x80;
    }
    let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
    let joined = hex.concat();
    format!(
        "{}-{}-{}-{}-{}",
        joined.get(0..8).unwrap_or_default(),
        joined.get(8..12).unwrap_or_default(),
        joined.get(12..16).unwrap_or_default(),
        joined.get(16..20).unwrap_or_default(),
        joined.get(20..32).unwrap_or_default()
    )
}

/// `FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)`
#[must_use]
pub fn temporary_uuid_directory() -> PathBuf {
    let temp = forward_slashes(&std::env::temp_dir().to_string_lossy());
    let temp = temp.trim_end_matches('/');
    PathBuf::from(format!("{temp}/{}", uuid_string()))
}

/// ファイル操作の種類（Cocoa のエラーコードが変わる）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileOperation {
    Read,
    Write,
}

fn win32_code(error: &io::Error) -> Option<i32> {
    error.raw_os_error()
}

/// `(NSCocoaErrorDomain の Code, NSLocalizedDescription)`
fn cocoa_code_and_message(error: &io::Error, operation: FileOperation) -> (i32, &'static str) {
    match (operation, win32_code(error)) {
        (FileOperation::Read, Some(2 | 3)) => (260, "The file doesn’t exist."),
        (FileOperation::Write, Some(2 | 3)) => (4, "The file doesn’t exist."),
        (FileOperation::Read, Some(5)) => (257, "You don’t have permission."),
        (FileOperation::Write, Some(5)) => (513, "You don’t have permission."),
        (FileOperation::Read, _) => (256, "The file couldn’t be opened."),
        (FileOperation::Write, _) => (512, "The file couldn’t be saved."),
    }
}

/// `String(describing: error)`（`NSError`）。`path` はユーザーが渡した文字列。
#[must_use]
pub fn cocoa_error_description(
    error: &io::Error,
    operation: FileOperation,
    path: &str,
    relative_url: bool,
) -> String {
    let (code, message) = cocoa_code_and_message(error, operation);
    let underlying = win32_code(error)
        .map(|c| format!("NSUnderlyingError=Win32Error(code: {c})"))
        .unwrap_or_default();
    let (url, file_path) = if relative_url {
        (file_url_description(path), forward_slashes(path))
    } else {
        let absolute = absolute_path(path);
        (
            format!(
                "file:///{}",
                percent_encode_path(absolute.trim_start_matches('/'))
            ),
            absolute,
        )
    };
    let mut parts = Vec::new();
    if !underlying.is_empty() {
        parts.push(underlying);
    }
    parts.push(format!("NSURL={url}"));
    parts.push(format!("NSFilePath={file_path}"));
    format!(
        "Error Domain=NSCocoaErrorDomain Code={code} \"{message}\"UserInfo={{{}}}",
        parts.join(", ")
    )
}

/// `error.localizedDescription`（ファイル操作の `NSError`）
#[must_use]
pub fn localized_description(error: &io::Error, operation: FileOperation) -> String {
    let (_, message) = cocoa_code_and_message(error, operation);
    format!("The operation could not be completed. {message}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crlf_converts_every_newline() {
        assert_eq!(crlf("a\nb\n"), "a\r\nb\r\n");
    }

    #[test]
    fn bold_wraps_with_escape_sequences() {
        assert_eq!(bold("x"), "\u{1B}[1mx\u{1B}[m");
    }

    #[test]
    fn percent_encoding_matches_file_urls() {
        assert_eq!(
            percent_encode_path("héllo wörld"),
            "h%C3%A9llo%20w%C3%B6rld"
        );
        assert_eq!(percent_encode_path("a/b-c_d.e"), "a/b-c_d.e");
    }

    #[test]
    fn uuid_has_the_standard_shape() {
        let text = uuid_string();
        assert_eq!(text.len(), 36);
        assert_eq!(text.chars().filter(|c| *c == '-').count(), 4);
        assert_eq!(text, text.to_uppercase());
        assert_eq!(text.chars().nth(14), Some('4'));
    }

    #[test]
    fn relative_url_description_has_the_base() {
        let text = file_url_description("./nonexistent-dir-for-test");
        assert!(text.starts_with("./nonexistent-dir-for-test -- file:///"));
        assert!(text.ends_with('/'));
    }

    #[test]
    fn empty_path_is_the_current_directory() {
        assert!(file_url_description("").starts_with("./ -- file:///"));
    }

    #[test]
    fn missing_file_error_reads_like_cocoa() {
        let error = io::Error::from_raw_os_error(2);
        let text = cocoa_error_description(&error, FileOperation::Read, "x.json", false);
        assert!(text.starts_with(
            "Error Domain=NSCocoaErrorDomain Code=260 \"The file doesn’t exist.\"UserInfo={"
        ));
        assert_eq!(
            localized_description(&error, FileOperation::Read),
            "The operation could not be completed. The file doesn’t exist."
        );
    }
}
