//! 設定アプリの起動。入力モードのアイコンのメニューから、client が頼んでくる。

use std::io;
use std::process::{Command, Stdio};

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
