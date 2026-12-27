//! 不具合を後から追うためのログ。`%APPDATA%\KuzuKey\logs\<部品>.log` に書く。
//!
//! IME なので、入力した文字や変換候補は書かない。エラーの文は引用符の中を伏せ、panic は場所だけを書く。
//! 呼び出し側も、入力した文字を引用符なしで本文に入れない。
//!
//! 昇格している（SYSTEM を含む）プロセスは書かない。利用者が書き換えられる場所なので、リンクを置かれると
//! 管理者の権限で別のファイルに書いてしまう。サンドボックス内のアプリは書けずに黙って終わる。

use std::fmt::Display;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{CloseHandle, SYSTEMTIME};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// 1 ファイルの上限。超える前に `<部品>.old.log` へ移す（部品ごとに 2 ファイルまで）。
const LIMIT: u64 = 256 * 1024;
/// 1 件の本文の上限（文字数）。
const MESSAGE_LIMIT: usize = 500;

static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

/// 書き出し先を決め、panic した場所を記録するようにする。2 回目以降は何もしない。
/// これを呼ぶまで（テストなど）はファイルに書かない。
pub fn init(component: &str) {
    PATH.get_or_init(|| {
        if elevated() {
            return None;
        }
        let path = crate::data_dir()?
            .join("logs")
            .join(format!("{component}.log"));
        let hooked = path.clone();
        let previous = std::panic::take_hook();
        // panic の文には入力した文字が入りうるので、場所だけを書く
        std::panic::set_hook(Box::new(move |info| {
            if let Some(location) = info.location() {
                record(&hooked, "PANIC", &location);
            }
            previous(info);
        }));
        Some(path)
    });
}

/// [`init`] して、起動を記録する。
pub fn start(component: &str) {
    init(component);
    write("INFO", &"start");
}

/// ファイルに 1 件書く。書けなくても何もしない。
pub fn write(level: &str, message: &dyn Display) {
    if let Some(Some(path)) = PATH.get() {
        record(path, level, message);
    }
}

/// 標準エラーとファイルにエラーを書く。[`log_error!`](crate::log_error) から使う。
pub fn error(message: &dyn Display) {
    // eprintln! は書けないと panic する
    let _ = writeln!(io::stderr(), "{message}");
    write("ERROR", message);
}

/// `eprintln!` と同じ書き方で、ログファイルにも残す。
#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => {
        $crate::log::error(&format_args!($($arg)*))
    };
}

/// 今の時刻（`2026-01-02 03:04:05`。この PC の時間帯）。
pub fn local_time() -> String {
    let mut time = SYSTEMTIME::default();
    // SAFETY: time は呼び出しの間生きている。
    unsafe { GetLocalTime(&mut time) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute, time.wSecond,
    )
}

/// 今日の (年, 月, 日)（この PC の時間帯）。
pub fn local_date() -> (i64, i64, i64) {
    let mut time = SYSTEMTIME::default();
    // SAFETY: time は呼び出しの間生きている。
    unsafe { GetLocalTime(&mut time) };
    (time.wYear.into(), time.wMonth.into(), time.wDay.into())
}

fn record(path: &Path, level: &str, message: &dyn Display) {
    let line = format!(
        "{} v{} pid={} {level} {}\n",
        local_time(),
        env!("CARGO_PKG_VERSION"),
        std::process::id(),
        redact(&message.to_string()),
    );
    let _ = append(path, &line, LIMIT);
}

/// 引用符と `` ` `` で囲まれた中身を伏せ、1 行にする。解析の失敗などの文には、読んだ値（入力した語）が
/// 引用されることがある。
fn redact(message: &str) -> String {
    let mut redacted = String::new();
    let mut quote = None;
    let mut escaped = false;
    for c in message.chars() {
        match quote {
            Some(_) if escaped => escaped = false,
            Some(_) if c == '\\' => escaped = true,
            Some(open) if c == open => {
                redacted.push(c);
                quote = None;
            }
            Some(_) => {}
            None if c == '"' || c == '`' => {
                redacted.push(c);
                redacted.push('…');
                quote = Some(c);
            }
            None => redacted.push(if c.is_control() { ' ' } else { c }),
        }
    }
    redacted.chars().take(MESSAGE_LIMIT).collect()
}

fn append(path: &Path, line: &str, limit: u64) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    let full = || fs::metadata(path).is_ok_and(|file| file.len() + line.len() as u64 > limit);
    // 移せないまま上限を超えるとき（ほかが開いたままなど）は書かない。他のプロセスが先に移していれば書く
    if full() && fs::rename(path, path.with_extension("old.log")).is_err() && full() {
        return Ok(());
    }
    // 追記で開いて 1 回で書くので、複数のプロセスの行は混ざらない
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

/// 調べられないときも昇格しているとみなす。
fn elevated() -> bool {
    // SAFETY: 自分のプロセスの擬似ハンドルと、呼び出しの間生きている出力先を渡し、得たトークンは閉じる。
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return true;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut length = 0;
        let read = GetTokenInformation(
            token,
            TokenElevation,
            (&raw mut elevation).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        );
        CloseHandle(token);
        read == 0 || elevation.TokenIsElevated != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_text_is_hidden() {
        assert_eq!(
            redact(r#"invalid type: string "ひみつ\"の語", expected u32"#),
            r#"invalid type: string "…", expected u32"#
        );
        assert_eq!(
            redact("unknown field `ひみつ`\nat 1"),
            "unknown field `…` at 1"
        );
        assert_eq!(redact(r#"message: "閉じていない"#), r#"message: "…"#);
        assert_eq!(redact(&"あ".repeat(600)).chars().count(), MESSAGE_LIMIT);
    }
}
