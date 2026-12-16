//! 「アップデート確認」と「今すぐ更新」。設定アプリは昇格せず、取得も実行もしない。
//! 更新は、導入先の launcher を昇格して起動し、自動アップデートと同じ検証を通して行う。

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use update_feed::{http, installed, manual::Outcome, version::Version};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{
    FOLDERID_ProgramFiles, SHGetKnownFolderPath, ShellExecuteExW, KF_FLAG_DEFAULT,
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// 配信元の最新版を確かめる。「今すぐ更新」で入れられる版なら、その版を返す。
fn newer_version(current: &str) -> Result<Option<String>, String> {
    let current = Version::parse(current)
        .ok_or_else(|| format!("このアプリの版（{current}）を読めません"))?;
    let latest = http::latest(&http::base())
        .map_err(fetch_failure)?
        .ok_or_else(|| "配信元の版の情報を読めませんでした".to_string())?;
    let offered = is_offered(
        latest.version,
        current,
        installed_launcher().is_some(),
        installed::display_version().as_deref(),
    );
    Ok(offered.then(|| latest.version.to_string()))
}

/// launcher と同じ判定（途中で失敗した導入は、今の版も入れ直す）。
/// 導入していない開発実行では、入れ直すものが無い。
fn is_offered(
    latest: Version,
    current: Version,
    is_installed: bool,
    display_version: Option<&str>,
) -> bool {
    let repair = is_installed && installed::needs_repair(current, display_version);
    installed::may_install(latest, current, repair)
}

// WinHTTP の失敗は OS に文言が無いので、番号だけを添えて言い直す
fn fetch_failure(error: std::io::Error) -> String {
    match error.raw_os_error() {
        Some(code @ 12000..=12999) => {
            format!("ネットワークに接続できないか、配信元に届きませんでした（コード {code}）")
        }
        _ => format!("配信元から版の情報を取得できませんでした（{error}）"),
    }
}

/// 導入先の launcher.exe。昇格させるので、利用者が変えられる環境変数や自分の場所からは決めない。
fn installed_launcher() -> Option<PathBuf> {
    // SAFETY: 返った文字列は、写してから解放する。
    let program_files = unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let folder = OsString::from_wide(path.as_wide());
        CoTaskMemFree(Some(path.0 as *const _));
        PathBuf::from(folder)
    };
    let launcher = program_files.join("KuzuKey").join("launcher.exe");
    launcher.is_file().then_some(launcher)
}

/// `launcher.exe --update-now` を管理者として起動し、終わるまで待って結果を返す。
fn run_elevated(launcher: &Path) -> Result<Option<Outcome>, String> {
    let file: Vec<u16> = launcher.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: 文字列は NUL 終端で呼び出しの間生きている。開いたプロセスのハンドルは閉じる。
    unsafe {
        // シェル拡張が起動に関わることがあるので、先に COM を初期化する
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: w!("--update-now"),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        let launched = ShellExecuteExW(&mut info);
        if com.is_ok() {
            CoUninitialize();
        }
        launched.map_err(|error| {
            if error.code() == ERROR_CANCELLED.to_hresult() {
                "管理者の許可がなかったので、更新を取りやめました。".to_string()
            } else {
                format!("更新を始められませんでした（{error}）")
            }
        })?;
        let mut code = 0;
        WaitForSingleObject(info.hProcess, INFINITE);
        let result = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        result.map_err(|error| format!("更新の結果を確かめられませんでした（{error}）"))?;
        Ok(Outcome::from_code(code))
    }
}

fn apply_update() -> Result<(), String> {
    let launcher = installed_launcher()
        .ok_or("インストールした KuzuKey が見つからないので、更新できません。")?;
    let reason = match run_elevated(&launcher)? {
        Some(Outcome::Started) => return Ok(()),
        Some(Outcome::UpToDate) => "すでに最新の版です。",
        Some(Outcome::Busy) => {
            "別の更新の処理が動いています。しばらくしてから、もう一度押してください。"
        }
        Some(Outcome::Network) => {
            "インストーラーを取得できませんでした。ネットワークを確かめて、もう一度押してください。"
        }
        Some(Outcome::Rejected) => {
            "取得したインストーラーが検証を通らなかったので、入れ替えませんでした。"
        }
        Some(Outcome::Failed) | None => "更新を始められませんでした。",
    };
    Err(reason.to_string())
}

// 通信と待ち合わせは時間がかかるので、画面のスレッドでは行わない
#[tauri::command]
pub async fn check_update(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let current = app.package_info().version.to_string();
    tauri::async_runtime::spawn_blocking(move || newer_version(&current))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn update_now() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(apply_update)
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_the_current_version_only_to_a_partial_install() {
        let current = Version(1, 0, 3);
        let offered = |latest, installed, display| is_offered(latest, current, installed, display);
        assert!(offered(current, true, Some("1.0.2")));
        assert!(offered(current, true, None));
        assert!(!offered(current, true, Some("1.0.3")));
        // 導入していない開発実行
        assert!(!offered(current, false, None));
        assert!(offered(Version(1, 0, 4), false, None));
        assert!(!offered(Version(1, 0, 2), true, Some("1.0.2")));
    }
}
