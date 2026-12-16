//! 取得したインストーラーの検証。取得した直後と、起動する直前に行う。
//!
//! HTTPS と SHA-256 は転送の破損と改ざんを防ぐが、配信元に別のビルドが置かれた場合は防げない。
//! そのため、Authenticode の署名が有効で署名者が本人であることと、版リソースの製品名・製品版を確かめる。
//! 失効確認（OCSP/CRL）は行わない（サインイン直後でネットワークが無くても適用できるようにするため）。
//!
//! 呼び出し側は、書き込みと削除を許さないハンドルを開いたまま呼ぶ（検査と実行の間に差し替えさせない）。

use super::state::Reason;
use std::ffi::c_void;
use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::{null, null_mut};
use update_feed::installed::may_install;
use update_feed::version::Version;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Security::Cryptography::{
    szOID_COMMON_NAME, CertCloseStore, CertFindCertificateInStore, CertFreeCertificateContext,
    CertGetNameStringW, CryptMsgClose, CryptMsgGetParam, CryptQueryObject, CERT_CONTEXT,
    CERT_FIND_SUBJECT_CERT, CERT_INFO, CERT_NAME_ATTR_TYPE,
    CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED, CERT_QUERY_FORMAT_FLAG_BINARY,
    CERT_QUERY_OBJECT_FILE, CMSG_SIGNER_CERT_INFO_PARAM, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
};
use windows_sys::Win32::Security::WinTrust::{
    WinVerifyTrust, WINTRUST_DATA, WINTRUST_FILE_INFO, WTD_CHOICE_FILE, WTD_REVOKE_NONE,
    WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO,
};

/// 期待する署名者の CN（共通のコード署名証明書。thumbprint は更新で変わるため CN で照合する）。
const EXPECTED_SIGNER: &str = "Open Source Developer Yuichiro Shinozaki";
const PRODUCT_NAME: &str = "KuzuKey";

/// 署名の検証を省いてよいか。`update-test` のビルドで、環境変数が明示されたときだけ真。
fn unsigned_allowed() -> bool {
    #[cfg(feature = "update-test")]
    {
        std::env::var_os("KUZUKEY_UPDATE_ALLOW_UNSIGNED").is_some_and(|value| value == "1")
    }
    #[cfg(not(feature = "update-test"))]
    {
        false
    }
}

/// 署名・署名者・製品名・製品版（`expected` と同じで、`may_install` を満たす）を確かめる。
pub fn verify(
    path: &Path,
    file: &File,
    expected: Version,
    current: Version,
    repair: bool,
) -> Result<(), Reason> {
    if !unsigned_allowed() {
        verify_signature(path, file)?;
    }
    let (name, version) = version_resource(path).ok_or(Reason::Product)?;
    if name != PRODUCT_NAME {
        return Err(Reason::Product);
    }
    if version != expected || !may_install(version, current, repair) {
        return Err(Reason::Version);
    }
    Ok(())
}

fn verify_signature(path: &Path, file: &File) -> Result<(), Reason> {
    if !signature_is_valid(path, file) {
        return Err(Reason::Signature);
    }
    match signer_common_name(path) {
        Some(name) if name == EXPECTED_SIGNER => Ok(()),
        _ => Err(Reason::Publisher),
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn signature_is_valid(path: &Path, file: &File) -> bool {
    let path = wide(path);
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: path.as_ptr(),
        hFile: file.as_raw_handle(),
        pgKnownSubject: null_mut(),
    };
    // WINTRUST_ACTION_GENERIC_VERIFY_V2 {00AAC56B-CD44-11d0-8CC2-00C04FC295EE}
    let mut action = windows_sys::core::GUID::from_u128(0x00aac56b_cd44_11d0_8cc2_00c04fc295ee);
    // SAFETY: ゼロ初期化した構造体に必要な項目を設定して渡す。state は VERIFY の後に CLOSE で解放する。
    unsafe {
        let mut data: WINTRUST_DATA = std::mem::zeroed();
        data.cbStruct = std::mem::size_of::<WINTRUST_DATA>() as u32;
        data.dwUIChoice = WTD_UI_NONE;
        data.fdwRevocationChecks = WTD_REVOKE_NONE;
        data.dwUnionChoice = WTD_CHOICE_FILE;
        data.Anonymous.pFile = &mut info;
        data.dwStateAction = WTD_STATEACTION_VERIFY;
        let status = WinVerifyTrust(
            INVALID_HANDLE_VALUE,
            &mut action,
            (&mut data as *mut WINTRUST_DATA).cast(),
        );
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(
            INVALID_HANDLE_VALUE,
            &mut action,
            (&mut data as *mut WINTRUST_DATA).cast(),
        );
        status == 0
    }
}

/// 埋め込み署名の最初の署名者の証明書から、CN を読む（CryptQueryObject の定番の手順）。
fn signer_common_name(path: &Path) -> Option<String> {
    let path = wide(path);
    let mut store = null_mut();
    let mut message: *mut c_void = null_mut();
    // SAFETY: 出力はいずれも自分の変数。得たハンドル・コンテキストは末尾で必ず解放する。
    unsafe {
        if CryptQueryObject(
            CERT_QUERY_OBJECT_FILE,
            path.as_ptr().cast(),
            CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
            CERT_QUERY_FORMAT_FLAG_BINARY,
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut store,
            &mut message,
            null_mut(),
        ) == 0
        {
            return None;
        }
        let name = (|| {
            let mut size = 0u32;
            if CryptMsgGetParam(
                message,
                CMSG_SIGNER_CERT_INFO_PARAM,
                0,
                null_mut(),
                &mut size,
            ) == 0
            {
                return None;
            }
            // CERT_INFO を指すポインタを含むため、8 バイト境界の領域に取る。
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            if CryptMsgGetParam(
                message,
                CMSG_SIGNER_CERT_INFO_PARAM,
                0,
                buffer.as_mut_ptr().cast(),
                &mut size,
            ) == 0
            {
                return None;
            }
            let certificate: *mut CERT_CONTEXT = CertFindCertificateInStore(
                store,
                X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
                0,
                CERT_FIND_SUBJECT_CERT,
                buffer.as_ptr().cast::<CERT_INFO>().cast(),
                null(),
            );
            if certificate.is_null() {
                return None;
            }
            let oid: *const c_void = szOID_COMMON_NAME.cast();
            let length =
                CertGetNameStringW(certificate, CERT_NAME_ATTR_TYPE, 0, oid, null_mut(), 0);
            let mut text = vec![0u16; length as usize];
            let written = CertGetNameStringW(
                certificate,
                CERT_NAME_ATTR_TYPE,
                0,
                oid,
                text.as_mut_ptr(),
                length,
            );
            CertFreeCertificateContext(certificate);
            if written <= 1 {
                return None;
            }
            Some(String::from_utf16_lossy(&text[..written as usize - 1]))
        })();
        CertCloseStore(store, 0);
        CryptMsgClose(message);
        name
    }
}

/// 版リソースの ProductName と、固定部の製品版の上位 3 要素。
fn version_resource(path: &Path) -> Option<(String, Version)> {
    let path = wide(path);
    // SAFETY: 取得した版情報は block の中にあり、返るポインタは block が生きている間だけ読む。
    unsafe {
        let mut ignored = 0u32;
        let size = GetFileVersionInfoSizeW(path.as_ptr(), &mut ignored);
        if size == 0 {
            return None;
        }
        let mut block = vec![0u64; (size as usize).div_ceil(8)];
        if GetFileVersionInfoW(path.as_ptr(), 0, size, block.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let query = |key: &str| {
            let key: Vec<u16> = key.encode_utf16().chain(Some(0)).collect();
            let mut value: *mut c_void = null_mut();
            let mut length = 0u32;
            let found =
                VerQueryValueW(block.as_ptr().cast(), key.as_ptr(), &mut value, &mut length);
            (found != 0 && !value.is_null() && length != 0).then_some((value, length as usize))
        };

        let (value, length) = query("\\")?;
        if length < std::mem::size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        let fixed = value.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        let version = Version(
            u64::from(fixed.dwProductVersionMS >> 16),
            u64::from(fixed.dwProductVersionMS & 0xffff),
            u64::from(fixed.dwProductVersionLS >> 16),
        );

        // Translation は（言語, コードページ）の組の並びで、長さはバイト数。
        let (value, length) = query("\\VarFileInfo\\Translation")?;
        let table = std::slice::from_raw_parts(value.cast::<u16>(), length / 2);
        let name = table.as_chunks::<2>().0.iter().find_map(|pair| {
            let key = format!(
                "\\StringFileInfo\\{:04x}{:04x}\\ProductName",
                pair[0], pair[1]
            );
            // 文字列の長さは文字数。Inno Setup は末尾を空白で埋める。
            let (value, length) = query(&key)?;
            let text = std::slice::from_raw_parts(value.cast::<u16>(), length);
            Some(
                String::from_utf16_lossy(text)
                    .trim_end_matches(['\0', ' '])
                    .to_string(),
            )
        })?;
        Some((name, version))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsigned_executable_is_rejected() {
        // このテスト実行ファイル自身は未署名。
        let me = std::env::current_exe().unwrap();
        let file = File::open(&me).unwrap();
        assert_eq!(verify_signature(&me, &file), Err(Reason::Signature));
        #[cfg(not(feature = "update-test"))]
        assert_eq!(
            verify(&me, &file, Version(9, 9, 9), Version(0, 0, 0), false),
            Err(Reason::Signature)
        );
    }

    #[cfg(not(feature = "update-test"))]
    #[test]
    fn unsigned_override_is_compiled_out_of_production_builds() {
        // 環境変数を書き換えずに判定だけを見る（並行テストへ影響させない）。
        assert!(!unsigned_allowed());
    }
}
