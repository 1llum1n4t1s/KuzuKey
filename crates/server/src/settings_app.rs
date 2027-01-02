use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use shared::pipe::Caller;
use shared::proto::open_settings_request::Page;

const EXE_NAME: &str = "kuzukey-settings.exe";

fn arguments(page: Page) -> &'static [&'static str] {
    match page {
        Page::General => &[],
        Page::Dictionary => &["--page=dictionary"],
    }
}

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

pub fn path() -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(EXE_NAME))
}

pub fn is_caller(caller: Caller, settings_app: &Path) -> bool {
    !caller.is_low_privileged().unwrap_or(false)
        && runs(caller, settings_app).unwrap_or_else(|error| {
            shared::log_error!("Failed to identify the caller: {error}");
            false
        })
}

fn runs(caller: Caller, exe: &Path) -> io::Result<bool> {
    Ok(caller.executable()?.canonicalize()? == exe.canonicalize()?)
}
