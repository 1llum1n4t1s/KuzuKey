//! リフレッシュトークンの保存（`%LOCALAPPDATA%\KuzuKey\google_drive.dat`）。DPAPI で、この利用者だけが
//! 読める形にする。

use std::io;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use user_dictionary_sync::store::{self, Paths};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

pub fn path(paths: &Paths) -> PathBuf {
    paths.local_dir.join("google_drive.dat")
}

/// `protect` なら暗号化し、そうでなければ元に戻す。
fn convert(bytes: &[u8], protect: bool) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(io::Error::other)?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: input は呼び出しの間だけ読まれる。output は成功したときに確保され、写してから LocalFree で返す。
    unsafe {
        let succeeded = if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if succeeded == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}

/// # Errors
/// 暗号化できない・書けないとき。
pub fn save(paths: &Paths, token: &str) -> io::Result<()> {
    std::fs::create_dir_all(&paths.local_dir)?;
    store::write_replacing(&path(paths), &convert(token.as_bytes(), true)?)
}

/// 許可を保存してから `commit` を行い、`commit` が失敗したら、保存する前の許可に戻す
/// （設定と許可が、別のアカウントを指さないようにする）。
///
/// # Errors
/// 外側は、前の許可を読めない・新しい許可を保存できないとき。内側は `commit` の失敗。
pub fn save_with<E>(
    paths: &Paths,
    token: &str,
    commit: impl FnOnce() -> Result<(), E>,
) -> io::Result<Result<(), E>> {
    let file = path(paths);
    let previous = match std::fs::read(&file) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    save(paths, token)?;
    let committed = commit();
    if committed.is_err() {
        let restored = match previous {
            Some(bytes) => store::write_replacing(&file, &bytes),
            None => remove_if_exists(&file),
        };
        if restored.is_err() {
            shared::log_error!("Failed to restore the previous Google Drive token");
        }
    }
    Ok(committed)
}

/// 無い・元に戻せないときは `None`。
pub fn load(paths: &Paths) -> Option<String> {
    let bytes = std::fs::read(path(paths)).ok()?;
    String::from_utf8(convert(&bytes, false).ok()?).ok()
}

pub(crate) fn remove_if_exists(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_is_stored_encrypted_and_restored() {
        let directory = tempfile::tempdir().unwrap();
        let paths = Paths {
            data_dir: directory.path().join("data"),
            local_dir: directory.path().join("local"),
        };
        assert_eq!(load(&paths), None);
        save(&paths, "refresh-token").unwrap();
        let stored = std::fs::read(path(&paths)).unwrap();
        assert!(!stored.windows(7).any(|window| window == b"refresh"));
        assert_eq!(load(&paths).as_deref(), Some("refresh-token"));
        std::fs::write(path(&paths), "broken").unwrap();
        assert_eq!(load(&paths), None);
    }

    #[test]
    fn a_failed_commit_keeps_the_previous_token() {
        let directory = tempfile::tempdir().unwrap();
        let paths = Paths {
            data_dir: directory.path().join("data"),
            local_dir: directory.path().join("local"),
        };
        assert_eq!(save_with(&paths, "first", || Err("no")).unwrap(), Err("no"));
        assert!(!path(&paths).exists());
        save_with(&paths, "first", || Ok::<_, ()>(()))
            .unwrap()
            .unwrap();
        assert_eq!(
            save_with(&paths, "second", || Err("no")).unwrap(),
            Err("no")
        );
        assert_eq!(load(&paths).as_deref(), Some("first"));
    }
}
