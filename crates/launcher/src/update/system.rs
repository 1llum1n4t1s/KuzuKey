//! 昇格・導入先・置き場・インストーラーの起動。

use std::ffi::{c_void, OsString};
use std::fs::File;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath};

/// Inno Setup のアンインストール情報（installer/Installer.iss の AppId）。
const UNINSTALL_KEY: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{6C095DB7-0AB3-40A5-A019-F2AD31F8810D}_is1";

/// 更新の置き場。昇格して、インストール先から動いているときだけ返す（それ以外は、更新を一切しない）。
/// 利用者が書ける場所は使わないので、環境変数も使わない。
pub fn update_dir() -> Option<PathBuf> {
    if !is_elevated() || !running_from_install_dir() {
        return None;
    }
    Some(program_files()?.join("KuzuKey").join("Update"))
}

/// インストーラーが記録した版。
pub fn installed_display_version() -> Option<String> {
    read_uninstall_value("DisplayVersion")?.into_string().ok()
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

fn running_from_install_dir() -> bool {
    let installed = read_uninstall_value("Inno Setup: App Path")
        .and_then(|path| std::fs::canonicalize(path).ok());
    let current = std::env::current_exe()
        .ok()
        .and_then(|exe| std::fs::canonicalize(exe.parent()?).ok());
    matches!((installed, current), (Some(installed), Some(current)) if installed == current)
}

fn read_uninstall_value(name: &str) -> Option<OsString> {
    let key: Vec<u16> = UNINSTALL_KEY.encode_utf16().chain(Some(0)).collect();
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let mut buffer = vec![0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: 名前は NUL 終端で、size は buffer のバイト数。
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    // size は終端の NUL を含むバイト数。
    let length = (size as usize / 2).saturating_sub(1);
    Some(OsString::from_wide(buffer.get(..length)?))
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
