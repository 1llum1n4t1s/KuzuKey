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

const LIMIT: u64 = 256 * 1024;
const MESSAGE_LIMIT: usize = 500;

static PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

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
        std::panic::set_hook(Box::new(move |info| {
            if let Some(location) = info.location() {
                record(&hooked, "PANIC", &location);
            }
            previous(info);
        }));
        Some(path)
    });
}

pub fn start(component: &str) {
    init(component);
    write("INFO", &"start");
}

pub fn write(level: &str, message: &dyn Display) {
    if let Some(Some(path)) = PATH.get() {
        record(path, level, message);
    }
}

pub fn error(message: &dyn Display) {
    let _ = writeln!(io::stderr(), "{message}");
    write("ERROR", message);
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => {
        $crate::log::error(&format_args!($($arg)*))
    };
}

pub fn local_time() -> String {
    let mut time = SYSTEMTIME::default();
    // SAFETY: time は呼び出しの間生きている。
    unsafe { GetLocalTime(&mut time) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute, time.wSecond,
    )
}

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
    if full() && fs::rename(path, path.with_extension("old.log")).is_err() && full() {
        return Ok(());
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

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
