//! 昇格・導入先・置き場・インストーラーの起動。

use std::ffi::{c_void, OsString};
use std::fs::File;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use std::time::Duration;
use update_feed::installed::uninstall_value;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::RemoteDesktop::{
    WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfo, WTSINFOW, WTS_CURRENT_SESSION,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath};

/// 更新の置き場。昇格して、インストール先から動いているときだけ返す（それ以外は、更新を一切しない）。
/// 利用者が書ける場所は使わないので、環境変数も使わない。
pub fn update_dir() -> Option<PathBuf> {
    if !is_elevated() || !running_from_install_dir() {
        return None;
    }
    Some(program_files()?.join("KuzuKey").join("Update"))
}

fn is_elevated() -> bool {
    // SAFETY: 出力は自分の変数で、開いたトークンは閉じる。
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        ) != 0;
        CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

/// このセッションにサインインしてからの時間。分からなければ `None`。
pub fn since_sign_in() -> Option<Duration> {
    let mut buffer = null_mut();
    let mut size = 0u32;
    // SAFETY: 出力は自分の変数。成功したときだけ、大きさを確かめて読み、解放する。
    let (logon, current) = unsafe {
        if WTSQuerySessionInformationW(
            null_mut(),
            WTS_CURRENT_SESSION,
            WTSSessionInfo,
            &mut buffer,
            &mut size,
        ) == 0
            || buffer.is_null()
        {
            return None;
        }
        let times = (size as usize >= std::mem::size_of::<WTSINFOW>()).then(|| {
            let info = buffer.cast::<WTSINFOW>().read_unaligned();
            (info.LogonTime, info.CurrentTime)
        });
        WTSFreeMemory(buffer.cast());
        times?
    };
    elapsed(logon, current)
}

/// FILETIME（100 ナノ秒単位）の差。サインインの時刻が無い（0）ときと、時計が戻ったときは `None`。
fn elapsed(from: i64, to: i64) -> Option<Duration> {
    let ticks = u64::try_from(to.checked_sub(from)?).ok()?;
    (from > 0).then(|| Duration::from_micros(ticks / 10))
}

fn running_from_install_dir() -> bool {
    let installed =
        uninstall_value("Inno Setup: App Path").and_then(|path| std::fs::canonicalize(path).ok());
    let current = std::env::current_exe()
        .ok()
        .and_then(|exe| std::fs::canonicalize(exe.parent()?).ok());
    matches!((installed, current), (Some(installed), Some(current)) if installed == current)
}

fn program_files() -> Option<PathBuf> {
    let mut path = null_mut();
    // SAFETY: 返った文字列は NUL まで読んでから、成否にかかわらず解放する。
    unsafe {
        let result = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut path);
        let folder = (result >= 0 && !path.is_null()).then(|| {
            let mut length = 0;
            while *path.add(length) != 0 {
                length += 1;
            }
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(
                path, length,
            )))
        });
        CoTaskMemFree(path as *const c_void);
        folder
    }
}

/// 他の起動分と同時に更新しないための排他。返った File を持っている間だけ有効。
pub fn lock(dir: &Path) -> Option<File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(dir.join("update.lock"))
        .ok()
}

/// 読み取りだけを共有して開く（開いている間は、書き換え・改名・削除ができない）。
pub fn open_protected(path: &Path) -> std::io::Result<File> {
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}

/// インストーラーを静かに起動する。終了は待たない（インストーラーが launcher を止めて入れ直す）。
pub fn spawn_installer(setup: &Path, dir: &Path) -> std::io::Result<()> {
    let temporary = dir.join("tmp");
    std::fs::create_dir_all(&temporary)?;
    Command::new(setup)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/NOCLOSEAPPLICATIONS",
            "/NORESTARTAPPLICATIONS",
            "/SP-",
            "/KUZUKEYUPDATE",
        ])
        .raw_arg(format!("/LOG=\"{}\"", dir.join("install.log").display()))
        .env("TEMP", &temporary)
        .env("TMP", &temporary)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_needs_a_known_time_that_is_not_in_the_future() {
        assert_eq!(elapsed(1, 10_000_001), Some(Duration::from_secs(1)));
        assert_eq!(elapsed(0, 10_000_000), None);
        assert_eq!(elapsed(2, 1), None);
    }
}
