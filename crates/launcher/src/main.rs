//! launcher.exe は 2 つのログオンタスクが起動する。引数なし（KuzuKey Startup。昇格しない）は server と ui を
//! 起動する。`--update`（KuzuKey Update。昇格する）は自動アップデートの適用と取得だけを行う。
//! `--update-now` は設定アプリの「今すぐ更新」が管理者の許可を得て起動し、結果を終了コードで返す。
//!
//! タスクが直接起動するので、配信版は窓を持たない exe にする（コンソールの窓を出さない）。コンソールを持つ
//! kuzukey-server.exe は、窓を作らせずに起動する。開発ビルドはコンソールのまま（記録が見え、ui・設定アプリも同じ
//! コンソールを使うので、それぞれに窓ができない）。タスクのプロセスは常駐の launcher そのものなので、タスクは
//! 電源・アイドルで止めず、利用者ごとに並べて起動する（installer の XML）。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod update;

use shared::instance::single_instance;
use shared::AppConfig;
use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::ptr::null;
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::w;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED};
use windows_sys::Win32::System::Com::{
    CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows_sys::Win32::System::Threading::{
    OpenMutexW, WaitForSingleObject, CREATE_NO_WINDOW, INFINITE, SYNCHRONIZATION_SYNCHRONIZE,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
    SHELLEXECUTEINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_SHUTTINGDOWN, SW_HIDE, SW_SHOWNOACTIVATE,
};

fn main() {
    match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(OsStr::to_str)
    {
        Some("--update") => run_updater(),
        // 常駐の更新係（--update）とは、置き場のロックで重ならないようにする
        Some("--update-now") => std::process::exit(update::update_now().code()),
        _ => run_resident(),
    }
}

/// 昇格して動く。利用者が書ける場所へは書かない（設定ファイルは自動アップデートの有効・無効を読むだけ）。
fn run_updater() {
    let Ok(Some(_instance)) = single_instance("Local\\KuzuKeyUpdater") else {
        return;
    };
    // 手動の導入中に、取得済みのインストーラーを重ねて走らせない
    wait_for_setup();
    // 取得済みの版があれば、インストーラーへ引き継いで終了する
    if update::startup() == update::Startup::Continue {
        update::run();
    }
}

fn run_resident() {
    // タスクは利用者ごとに並べて起動する（Parallel）ので、同じセッションでの重なり（インストーラーの /Run・
    // 手で起動したもの）はここで防ぐ
    let Ok(Some(_instance)) = single_instance("Local\\KuzuKeyLauncher") else {
        return;
    };
    // 昇格して動く更新係は記録しない（install.log と state.json がある）
    shared::log::start("launcher");
    wait_for_setup();

    ensure_settings();

    let mut server = start_server();
    let ui = start_ui();
    reopen_settings();

    let server = thread::spawn(move || {
        if let Ok(status) = server.wait() {
            shared::log::write("INFO", &format_args!("kuzukey-server.exe ended: {status}"));
        }
    });
    keep_ui_running(ui, start_ui, || server.is_finished());
    let _ = server.join();
}

/// ui が終わったら起動し直す（ui が無いと、client がつながれず IME 全体が使えない）。
/// server が終わっていれば、起動し直さずに戻る。サインアウトの間は待つ（取り消されたら起動し直す）。
fn keep_ui_running(
    mut ui: Option<OwnedHandle>,
    mut start: impl FnMut() -> Option<OwnedHandle>,
    server_ended: impl Fn() -> bool,
) {
    let mut delay = UI_RESTART_DELAY;
    loop {
        let started = Instant::now();
        if let Some(ui) = &ui {
            // SAFETY: ハンドルは ui が持っている間有効。
            unsafe { WaitForSingleObject(ui.as_raw_handle(), INFINITE) };
        }
        let lived = started.elapsed();
        delay = restart_delay(delay, lived);
        // すぐには起動しない。インストーラーとアンインストーラーは、ui に続けて launcher も止める
        let due = Instant::now() + delay;
        while Instant::now() < due || setup_running() || shutting_down() {
            if server_ended() {
                return;
            }
            thread::sleep(Duration::from_secs(1));
        }
        if server_ended() {
            return;
        }
        shared::log::write(
            "INFO",
            &format_args!("ui.exe ended after {}s; restarting", lived.as_secs()),
        );
        ui = start();
    }
}

fn shutting_down() -> bool {
    // SAFETY: 引数は定数だけ。
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

const UI_RESTART_DELAY: Duration = Duration::from_secs(3);
const MAX_UI_RESTART_DELAY: Duration = Duration::from_secs(30 * 60);
/// これより長く動いていれば、落ち続けているとはみなさない
const UI_STABLE: Duration = Duration::from_secs(60);

/// 次に起動し直すまでの間隔。すぐに落ち続ける間は、`previous` の倍にする。
fn restart_delay(previous: Duration, lived: Duration) -> Duration {
    if lived >= UI_STABLE {
        UI_RESTART_DELAY
    } else {
        (previous * 2).min(MAX_UI_RESTART_DELAY)
    }
}

/// 設定ファイルが無ければ既定の内容で作る（読み込みは使う各プロセスが行う）。あるファイルは書き換えない
/// （この版が知らない項目を落とし、設定アプリの保存とも競合するため）。読めなくても起動は続ける
/// （直すか消すかは利用者が決める。設定アプリが理由を出す）。
fn ensure_settings() {
    let missing =
        shared::settings_path().is_some_and(|path| matches!(path.try_exists(), Ok(false)));
    let result = if missing {
        AppConfig::default().try_write()
    } else {
        AppConfig::try_read().map(drop)
    };
    if let Err(error) = result {
        shared::log_error!("{error}");
    }
}

/// インストーラーがこのセッションで開いていた設定アプリを終了したときは、開き直す。印の `reopen-settings` は
/// 終了したセッションの番号を持ち、導入の直後だけ使う（導入先は昇格しない launcher からは書けないので、消さずに時刻で見分ける）。
fn reopen_settings() {
    let marker = sibling("reopen-settings");
    let recent = std::fs::metadata(&marker)
        .and_then(|marker| marker.modified())
        .ok()
        .and_then(|time| time.elapsed().ok())
        .is_some_and(|age| age < REOPEN_WITHIN);
    if !recent {
        return;
    }
    // 開いていなかった利用者のセッションでは開かない
    let (Ok(session), Ok(sessions)) = (shared::pipe::session_id(), std::fs::read_to_string(marker))
    else {
        return;
    };
    if !sessions
        .split(',')
        .any(|id| id.parse::<u32>() == Ok(session))
    {
        return;
    }
    if let Err(error) = Command::new(sibling("kuzukey-settings.exe"))
        .arg("--updated")
        .spawn()
    {
        shared::log_error!("Failed to start kuzukey-settings.exe: {error}");
    }
}

const REOPEN_WITHIN: Duration = Duration::from_secs(120);

/// インストーラーがファイルを入れ替えている間は待つ（installer/Installer.iss が持つ mutex）。
fn wait_for_setup() {
    while setup_running() {
        thread::sleep(Duration::from_secs(2));
    }
}

/// インストーラーがファイルを入れ替えている最中か。
fn setup_running() -> bool {
    // SAFETY: 名前は NUL 終端で、開けたハンドルは閉じる。
    unsafe {
        let handle = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, w!("Global\\KuzuKeySetup"));
        if handle.is_null() {
            // 昇格したインストーラーの mutex は開けないことがある
            GetLastError() == ERROR_ACCESS_DENIED
        } else {
            CloseHandle(handle);
            true
        }
    }
}

/// 自分の隣の exe。名前の解決に頼らない。
fn sibling(exe: &str) -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|launcher| Some(launcher.parent()?.join(exe)))
        .unwrap_or_else(|| panic!("Failed to locate {exe}"))
}

fn start_server() -> Child {
    let mut child = Command::new(sibling("kuzukey-server.exe"))
        // 配信版の launcher はコンソールを持たないので、そのままでは server に新しいコンソールの窓ができる
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| {
            shared::log_error!("Failed to start kuzukey-server.exe: {error}");
            panic!("Failed to start kuzukey-server.exe: {error}")
        });

    let stdout = child.stdout.take().expect("Failed to capture stdout");
    let stdout_reader = BufReader::new(stdout);
    thread::spawn(move || {
        // 読めない行は飛ばして、読み続ける（読むのをやめると、子プロセスが書けなくなる）
        for line in stdout_reader.lines() {
            let Ok(line) = line else { continue };
            println!("[server]: {line}");
        }
    });

    let stderr = child.stderr.take().expect("Failed to capture stderr");
    let stderr_reader = BufReader::new(stderr);
    thread::spawn(move || {
        for line in stderr_reader.lines() {
            let Ok(line) = line else { continue };
            eprintln!("[server]: {line}");
        }
    });

    child
}

/// ui.exe は ShellExecute で起動する。配信版の ui.exe は uiAccess のマニフェストを持ち、
/// CreateProcess では起動できない（ERROR_ELEVATION_REQUIRED）。
fn start_ui() -> Option<OwnedHandle> {
    let path = sibling("ui.exe");
    let file = wide(path.as_os_str());
    let directory = wide(path.parent()?.as_os_str());
    // SAFETY: 文字列は NUL 終端で呼び出しの間生きている。構造体の残りは 0 でよい。
    unsafe {
        // シェル拡張が起動に関わることがあるので、先に COM を初期化する
        CoInitializeEx(
            null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        info.lpFile = file.as_ptr();
        info.lpDirectory = directory.as_ptr();
        // 開発ビルドの ui はコンソールアプリなので、コンソールの窓を隠して起動する。配信版は窓を持たない exe で、
        // ここの値は ui が最初に窓を出すときの出し方の代わりに使われうるので、隠さず、入力先を奪わない出し方にする
        info.nShow = if cfg!(debug_assertions) {
            SW_HIDE
        } else {
            SW_SHOWNOACTIVATE
        };
        if ShellExecuteExW(&mut info) == 0 || info.hProcess.is_null() {
            shared::log_error!(
                "Failed to start ui.exe: {}",
                std::io::Error::last_os_error()
            );
            return None;
        }
        Some(OwnedHandle::from_raw_handle(info.hProcess))
    }
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn the_ui_is_restarted_until_the_server_ends() {
        let child = Command::new("cmd.exe").args(["/c", "exit"]).spawn();
        let starts = Cell::new(0);
        let start = || {
            starts.set(starts.get() + 1);
            None
        };
        keep_ui_running(Some(child.unwrap().into()), start, || starts.get() == 1);
        assert_eq!(starts.get(), 1);
    }
}
