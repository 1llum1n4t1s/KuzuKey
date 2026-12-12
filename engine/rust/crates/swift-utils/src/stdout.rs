//! Swift の `print(_:)`。
//!
//! Windows の Swift は標準出力を CRT のテキストモードで書くので、`\n` が `\r\n` になる。
//! Rust の `println!` は `\n` のままなので、`print` を移した箇所ではこちらを使う。

use std::io::Write;

/// 行末の表記（`print` が書く形）
#[cfg(windows)]
const NEWLINE: &str = "\r\n";
#[cfg(not(windows))]
const NEWLINE: &str = "\n";

/// `text` と改行を標準出力へ書く。書けなくても何もしない（`print` は失敗を報告しない）。
pub fn print_line(text: &str) {
    let text = if cfg!(windows) {
        text.replace('\n', NEWLINE)
    } else {
        text.to_owned()
    };
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes());
    let _ = out.write_all(NEWLINE.as_bytes());
}
