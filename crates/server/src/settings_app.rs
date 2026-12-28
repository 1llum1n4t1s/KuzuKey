//! 設定アプリの起動（入力モードのアイコンのメニューから、client が頼んでくる）と、呼び出し元の見分け。

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use shared::pipe::Caller;
use shared::proto::open_settings_request::Page;

const EXE_NAME: &str = "kuzukey-settings.exe";

/// 起動するときの引数。設定アプリの `initial_page` が読む。
fn arguments(page: Page) -> &'static [&'static str] {
    match page {
        Page::General => &[],
        Page::Dictionary => &["--page=dictionary"],
    }
}

/// server の隣の設定アプリを起動する。server は昇格していないので、設定アプリも昇格しない。
pub fn open(page: Page) -> io::Result<()> {
    let exe = std::env::current_exe()?.with_file_name(EXE_NAME);
    Command::new(exe)
        .args(arguments(page))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

/// server の隣の設定アプリ。
pub fn path() -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(EXE_NAME))
}

/// 呼び出し元が、`settings_app` を動かしている設定アプリか。
pub fn is_caller(caller: Caller, settings_app: &Path) -> bool {
    // 権限の低いアプリも、本物の exe を起動して中身を乗っ取れるので断る。昇格した設定アプリの権限は
    // 調べられないので、低いと分かったときだけにする
    !caller.is_low_privileged().unwrap_or(false)
        && runs(caller, settings_app).unwrap_or_else(|error| {
            shared::log_error!("Failed to identify the caller: {error}");
            false
        })
}

/// 呼び出し元が動かしているのが `exe` か。リンクや大文字・小文字の書き方の違いは見ない。
fn runs(caller: Caller, exe: &Path) -> io::Result<bool> {
    Ok(caller.executable()?.canonicalize()? == exe.canonicalize()?)
}
