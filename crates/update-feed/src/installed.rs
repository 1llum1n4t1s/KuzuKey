//! 導入の記録（Inno Setup のアンインストール情報）と、適用してよい版の判定。
//! launcher の更新と、設定アプリの「アップデート確認」で同じものを使う。

use crate::version::Version;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY,
};

/// Inno Setup のアンインストール情報（installer/Installer.iss の AppId）。
const UNINSTALL_KEY: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{6C095DB7-0AB3-40A5-A019-F2AD31F8810D}_is1";

/// インストーラーが記録した版。
pub fn display_version() -> Option<String> {
    uninstall_value("DisplayVersion")?.into_string().ok()
}

/// アンインストール情報の文字列の値。
pub fn uninstall_value(name: &str) -> Option<OsString> {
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

/// 導入先の版 `current` と、インストーラーが記録した版が違う（途中で失敗した導入で、一部だけが新しい版になった）。
pub fn needs_repair(current: Version, display_version: Option<&str>) -> bool {
    display_version.and_then(Version::numeric_prefix) != Some(current)
}

/// 適用してよい版。今より新しい版と、導入し直しが要るときの今の版。ダウングレードはしない。
pub fn may_install(version: Version, current: Version, repair: bool) -> bool {
    version > current || (repair && version == current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reinstalls_the_current_version_only_after_a_partial_install() {
        let current = Version(0, 1, 0);
        for (display, repair) in [
            (Some("0.1.0"), false),
            (Some("0.1.0-alpha.1"), false),
            (Some("0.0.9"), true),
            (None, true),
        ] {
            assert_eq!(needs_repair(current, display), repair, "{display:?}");
            assert_eq!(may_install(current, current, repair), repair);
            assert!(may_install(Version(0, 1, 1), current, repair));
            assert!(!may_install(Version(0, 0, 9), current, repair));
        }
    }
}
