//! 同じ役割のプロセスがセッションの中で重ならないようにする、名前付きの mutex。

use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};

use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::Threading::CreateMutexW;

/// `name` の mutex を持つプロセスがいなければ、印を返す（落とすまで有効）。いれば `Ok(None)`。
///
/// # Errors
/// mutex を作れないとき。
pub fn single_instance(name: &str) -> io::Result<Option<OwnedHandle>> {
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: name は NUL 終端で、返ったハンドルは OwnedHandle が閉じる。
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let existed = GetLastError() == ERROR_ALREADY_EXISTS;
        let handle = OwnedHandle::from_raw_handle(handle);
        Ok((!existed).then_some(handle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_holds_the_name_at_a_time() {
        // 本番の名前は使わない
        let name = format!("Local\\KuzuKeyInstanceTest{}", std::process::id());
        let first = single_instance(&name).unwrap();
        assert!(first.is_some());
        assert!(single_instance(&name).unwrap().is_none());
        drop(first);
        assert!(single_instance(&name).unwrap().is_some());
    }
}
