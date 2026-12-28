// obtain useraccess privileges from system applications
// cf: https://github.com/killtimer0/uiaccess/

use std::{ffi::c_void, ptr::addr_of_mut};

use anyhow::Result;
use windows::{
    core::{Owned, BOOL, PWSTR},
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{
            DuplicateTokenEx, GetTokenInformation, LookupPrivilegeValueW, PrivilegeCheck,
            SecurityAnonymous, SecurityImpersonation, SetTokenInformation, TokenImpersonation,
            TokenPrimary, TokenSessionId, TokenUIAccess, PRIVILEGE_SET, SE_TCB_NAME,
            TOKEN_ACCESS_MASK, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE,
            TOKEN_IMPERSONATE, TOKEN_QUERY,
        },
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
                TH32CS_SNAPPROCESS,
            },
            Environment::GetCommandLineW,
            SystemServices::PRIVILEGE_SET_ALL_NECESSARY,
            Threading::{
                CreateProcessAsUserW, ExitProcess, GetCurrentProcess, GetExitCodeProcess,
                GetStartupInfoW, OpenProcess, OpenProcessToken, SetThreadToken,
                WaitForSingleObject, INFINITE, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
                PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
            },
        },
    },
};

/// `PROCESSENTRY32W::szExeFile`（NUL 終端）が winlogon の実行ファイル名か。
fn is_winlogon(exe_file: &[u16]) -> bool {
    let end = exe_file
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(exe_file.len());
    String::from_utf16_lossy(&exe_file[..end]).eq_ignore_ascii_case("winlogon.exe")
}

/// get token from current process
fn open_current_process_token() -> Result<HANDLE> {
    let mut h_token = HANDLE::default();
    unsafe {
        if let Ok(()) = OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_DUPLICATE | TOKEN_QUERY,
            &mut h_token,
        ) {
            Ok(h_token)
        } else {
            anyhow::bail!("OpenProcessToken failed");
        }
    }
}

/// check for ui access
pub fn check_for_ui_access() -> Result<bool> {
    let mut token_ui_access: BOOL = false.into();
    let mut token_len: u32 = 0;

    unsafe {
        let h_token = open_current_process_token()?;
        let success = GetTokenInformation(
            h_token,
            TokenUIAccess,
            Some(&mut token_ui_access as *mut _ as *mut _),
            std::mem::size_of::<BOOL>() as u32,
            &mut token_len,
        );
        let _ = CloseHandle(h_token);
        if let Ok(()) = success {
            Ok(token_ui_access.as_bool())
        } else {
            anyhow::bail!("GetTokenInformation failed {success:?}");
        }
    }
}

pub fn duplicate_winlogon_token(
    session_id: u32,
    desired_access: TOKEN_ACCESS_MASK,
    h_token: &mut HANDLE,
) -> Result<()> {
    let mut privilege_set = PRIVILEGE_SET {
        PrivilegeCount: 1,
        Control: PRIVILEGE_SET_ALL_NECESSARY,
        ..Default::default()
    };

    unsafe {
        LookupPrivilegeValueW(None, SE_TCB_NAME, &mut privilege_set.Privilege[0].Luid)?;

        // 失敗は Err で返る
        let snapshot = Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);

        let mut process_entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };

        let mut next = Process32FirstW(*snapshot, &mut process_entry);
        while next.is_ok() {
            if is_winlogon(&process_entry.szExeFile) {
                // 列挙の後に終わったものや、同じ名前の開けないプロセスは飛ばす
                let Ok(process) = OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    process_entry.th32ProcessID,
                ) else {
                    next = Process32NextW(*snapshot, &mut process_entry);
                    continue;
                };
                let process = Owned::new(process);

                let mut token = Owned::new(HANDLE::default());
                if OpenProcessToken(*process, TOKEN_QUERY | TOKEN_DUPLICATE, &mut *token).is_err() {
                    next = Process32NextW(*snapshot, &mut process_entry);
                    continue;
                }

                let mut privilege_result = BOOL::default();
                PrivilegeCheck(*token, &mut privilege_set as *mut _, &mut privilege_result)?;

                let mut token_session_id: u32 = 0;
                let mut token_info_length: u32 = 0;

                GetTokenInformation(
                    *token,
                    TokenSessionId,
                    Some(addr_of_mut!(token_session_id) as *mut c_void),
                    std::mem::size_of::<u32>() as u32,
                    &mut token_info_length,
                )?;

                // 別のセッション（コンソールと RDP、ユーザーの切り替え）の winlogon も列挙されるので飛ばす。
                // SE_TCB を持たない同じ名前のプロセスも飛ばす
                if privilege_result.as_bool() && token_session_id == session_id {
                    DuplicateTokenEx(
                        *token,
                        desired_access,
                        None,
                        SecurityImpersonation,
                        TokenImpersonation,
                        h_token,
                    )?;
                    return Ok(());
                }
            }
            next = Process32NextW(*snapshot, &mut process_entry);
        }
    }

    anyhow::bail!("winlogon not found in the current session")
}

pub fn create_uiaccess_token(token_handle: &mut HANDLE) -> Result<()> {
    unsafe {
        let mut token_self = Owned::new(HANDLE::default());
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_DUPLICATE,
            &mut *token_self,
        )?;

        let mut session_id = 0;
        let mut token_info_length = 0;

        GetTokenInformation(
            *token_self,
            TokenSessionId,
            Some(addr_of_mut!(session_id) as *mut c_void),
            std::mem::size_of::<u32>() as u32,
            &mut token_info_length,
        )?;

        let mut system_token_handle = Owned::new(HANDLE::default());
        duplicate_winlogon_token(session_id, TOKEN_IMPERSONATE, &mut system_token_handle)?;

        SetThreadToken(None, Some(*system_token_handle))?;
        DuplicateTokenEx(
            *token_self,
            TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT,
            None,
            SecurityAnonymous,
            TokenPrimary,
            token_handle,
        )?;

        let ui_access: BOOL = true.into();

        SetTokenInformation(
            *token_handle,
            TokenUIAccess,
            &ui_access as *const _ as *mut _,
            std::mem::size_of::<BOOL>() as u32,
        )?;
    }

    Ok(())
}

pub fn prepare_uiaccess_token() -> Result<()> {
    let ui_access = check_for_ui_access()?;
    if ui_access {
        println!("UIAccess is already enabled");
        return Ok(());
    }

    // 安全性: 空のハンドルは閉じない。作れたものだけを、抜けるときに閉じる
    let mut token_handle = unsafe { Owned::new(HANDLE::default()) };
    create_uiaccess_token(&mut token_handle)?;

    let mut startup_info = STARTUPINFOW::default();
    let mut process_info = PROCESS_INFORMATION::default();

    unsafe {
        GetStartupInfoW(&mut startup_info);
        CreateProcessAsUserW(
            Some(*token_handle),
            None,
            Some(PWSTR(GetCommandLineW().as_ptr() as *mut u16)),
            None,
            None,
            false,
            PROCESS_CREATION_FLAGS::default(),
            None,
            None,
            &startup_info,
            &mut process_info,
        )?;

        println!("Process created with UIAccess token");
        let _ = CloseHandle(process_info.hThread);
        // launcher はこのプロセスの終わりを ui の終わりとみなすので、起動した ui と一緒に終わる
        WaitForSingleObject(process_info.hProcess, INFINITE);
        let mut code = 1;
        let _ = GetExitCodeProcess(process_info.hProcess, &mut code);
        ExitProcess(code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str) -> [u16; 260] {
        let mut buffer = [0; 260];
        for (slot, unit) in buffer.iter_mut().zip(name.encode_utf16()) {
            *slot = unit;
        }
        buffer
    }

    #[test]
    fn only_winlogon_exe_is_winlogon() {
        assert!(is_winlogon(&entry("winlogon.exe")));
        assert!(is_winlogon(&entry("WinLogon.EXE")));
        assert!(!is_winlogon(&entry("fakewinlogon.exe")));
        assert!(!is_winlogon(&entry("winlogon.exe.scr")));
        // 下位の 8bit だけを見ると winlogon.exe になる名前
        assert!(!is_winlogon(&entry("\u{0177}inlogon.exe")));
        assert!(!is_winlogon(&entry("メモ帳.exe")));
    }
}
