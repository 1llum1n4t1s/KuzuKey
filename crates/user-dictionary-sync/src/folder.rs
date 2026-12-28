//! 同期フォルダー（`<選んだフォルダー>\KuzuKey\UserDictionary`）の入出力。
//!
//! フォルダーを調べて読み書きするのは server だけ（設定アプリは、選んだフォルダーを確かめて保存するときに限る）。
//! ファイルの中身からパスを作らない。読むのは、列挙で得たファイル名のファイルだけ。

use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use crate::format::MAX_FILE_BYTES;
use crate::store::{modified_nanos, write_replacing_unsynced};

/// 選んだフォルダーの下の置き場。
pub fn sync_dir(base: &Path) -> PathBuf {
    base.join("KuzuKey").join("UserDictionary")
}

/// 選んだフォルダーが使えない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderError {
    /// 絶対パスでない・`..` を含む。
    NotAbsolute,
    NotUtf8,
    /// KuzuKey 自身の置き場（`%APPDATA%\KuzuKey`・`%LOCALAPPDATA%\KuzuKey`・導入先）の中。
    Forbidden,
    /// フォルダーが無い。
    Missing,
    /// 置き場を作れない・試し書きできない。
    Unwritable,
}

impl std::fmt::Display for FolderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            FolderError::NotAbsolute => "フォルダーの場所が正しくありません",
            FolderError::NotUtf8 => "このフォルダーの名前は使えません",
            FolderError::Forbidden => "KuzuKey の保存先の中のフォルダーは選べません",
            FolderError::Missing => "フォルダーが見つかりません",
            FolderError::Unwritable => {
                "このフォルダーには書き込めません。別のフォルダーを選んでください"
            }
        })
    }
}

impl std::error::Error for FolderError {}

fn lowered(path: &Path) -> Vec<String> {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy().to_lowercase())
        .collect()
}

/// `inner` が `outer` と同じか、その下か。大文字小文字は区別しない。
fn is_inside(inner: &Path, outer: &Path) -> bool {
    let (inner, outer) = (lowered(inner), lowered(outer));
    inner.len() >= outer.len() && inner[..outer.len()] == outer[..]
}

/// 選ばれたフォルダーを、同期フォルダーの元（`KuzuKey\UserDictionary` を付ける前）に直して確かめる。
/// 末尾が `KuzuKey\UserDictionary` なら上に直す。末尾が `KuzuKey` で中に `UserDictionary`
/// フォルダーがあるとき（別の PC が作った置き場）も、上に直す。絶対パスで UTF-8 であり、`forbidden`
/// （KuzuKey の置き場）の中や、それを含む場所でないこと。
///
/// # Errors
/// 使えないフォルダーのとき。
pub fn normalize_choice(picked: &Path, forbidden: &[PathBuf]) -> Result<PathBuf, FolderError> {
    if picked.to_str().is_none() {
        return Err(FolderError::NotUtf8);
    }
    if !picked.is_absolute()
        || picked
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err(FolderError::NotAbsolute);
    }
    let mut base = picked.to_path_buf();
    let names = lowered(&base);
    if names.len() >= 3
        && names[names.len() - 1] == "userdictionary"
        && names[names.len() - 2] == "kuzukey"
    {
        base.pop();
        base.pop();
    } else if names.last().is_some_and(|name| name == "kuzukey")
        && base.join("UserDictionary").is_dir()
    {
        base.pop();
    }
    check_location(&base, forbidden)?;
    Ok(base)
}

/// 同期フォルダーの元が、KuzuKey の置き場の中や、それを含む場所でないことを確かめる。
/// 実在するパスは、リンクなどをたどった実際の場所でも比べる。
///
/// # Errors
/// `Forbidden`・`NotAbsolute`・`NotUtf8`。
pub fn check_location(base: &Path, forbidden: &[PathBuf]) -> Result<(), FolderError> {
    if base.to_str().is_none() {
        return Err(FolderError::NotUtf8);
    }
    if !base.is_absolute() {
        return Err(FolderError::NotAbsolute);
    }
    let target = sync_dir(base);
    let real_target = std::fs::canonicalize(base).ok().map(|real| sync_dir(&real));
    // base より下（`KuzuKey\UserDictionary`）がリンクのこともあるので、実在するいちばん深い所もたどる
    let real_deepest = target.ancestors().find_map(|ancestor| {
        let rest = target.strip_prefix(ancestor).ok()?;
        Some(std::fs::canonicalize(ancestor).ok()?.join(rest))
    });
    for place in forbidden {
        let real_place = std::fs::canonicalize(place).ok();
        let clash =
            |target: &Path, place: &Path| is_inside(target, place) || is_inside(place, target);
        let targets = [Some(&target), real_target.as_ref(), real_deepest.as_ref()];
        if targets.into_iter().flatten().any(|target| {
            clash(target, place)
                || real_place
                    .as_deref()
                    .is_some_and(|real| clash(target, real))
        }) {
            return Err(FolderError::Forbidden);
        }
    }
    Ok(())
}

/// 置き場（`KuzuKey\UserDictionary`）を作り、試し書きして、その場所を返す。選んだフォルダー自体は作らない。
///
/// # Errors
/// フォルダーが無い・作れない・書けないとき。
pub fn prepare(base: &Path) -> Result<PathBuf, FolderError> {
    if !base.is_dir() {
        return Err(FolderError::Missing);
    }
    let directory = sync_dir(base);
    std::fs::create_dir_all(&directory).map_err(|_| FolderError::Unwritable)?;
    let probe = directory.join(format!("~write-test-{}.tmp", std::process::id()));
    let written = std::fs::write(&probe, b"test");
    let _ = std::fs::remove_file(&probe);
    written.map_err(|_| FolderError::Unwritable)?;
    Ok(directory)
}

/// 置き場にあるファイル 1 つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub len: u64,
    /// 更新時刻（UNIX 時刻のナノ秒）。
    pub modified: u64,
}

/// 端末ファイルとして読む名前か。`.json` で終わり、`.` や `~` で始まらない。
fn is_device_file_name(name: &str) -> bool {
    name.len() > ".json".len()
        && name.to_ascii_lowercase().ends_with(".json")
        && !name.starts_with(['.', '~'])
}

/// 置き場の端末ファイルを名前の順に挙げる。競合コピー（`<id>-PC.json`・`<id> (1).json`）も含む。
/// 置き場が無ければ空。
///
/// # Errors
/// フォルダーを調べられなかったとき。
pub fn list(directory: &Path) -> io::Result<Vec<Listed>> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut listed = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !is_device_file_name(&name) {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        listed.push(Listed {
            len: metadata.len(),
            modified: modified_nanos(&metadata).unwrap_or(0),
            name,
        });
    }
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(listed)
}

/// 置き場の 1 ファイルの今の大きさと更新時刻。
pub fn stat(directory: &Path, name: &str) -> Option<Listed> {
    let metadata = std::fs::metadata(directory.join(name)).ok()?;
    metadata.is_file().then(|| Listed {
        name: name.to_string(),
        len: metadata.len(),
        modified: modified_nanos(&metadata).unwrap_or(0),
    })
}

/// 列挙で得たファイルを読む。上限（64 MiB）を超える分は読まず、`Ok(None)`。
pub fn read(directory: &Path, listed: &Listed) -> io::Result<Option<Vec<u8>>> {
    if listed.len > MAX_FILE_BYTES {
        return Ok(None);
    }
    let file = std::fs::File::open(directory.join(&listed.name))?;
    // 調べた後に大きくなっても、上限より先は読まない
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= MAX_FILE_BYTES).then_some(bytes))
}

/// 自分の端末ファイル（`<端末 ID>.json`）を書く。同じフォルダーの `~<id>.json.tmp` に書いて置き換える。
/// ほかの端末が読める上限（64 MiB）を超える内容は書かず、`FileTooLarge` を返す。
pub fn publish(directory: &Path, device: &str, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    std::fs::create_dir_all(directory)?;
    write_replacing_unsynced(&directory.join(format!("{device}.json")), bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(path: &str) -> PathBuf {
        PathBuf::from(path)
    }

    #[test]
    fn choice_is_normalized_and_checked() {
        let forbidden = [
            dir(r"C:\Users\x\AppData\Roaming\KuzuKey"),
            dir(r"C:\Users\x\AppData\Local\KuzuKey"),
            dir(r"C:\Program Files\KuzuKey"),
        ];
        // 末尾が KuzuKey\UserDictionary なら上に直す
        assert_eq!(
            normalize_choice(&dir(r"D:\OneDrive\KuzuKey\UserDictionary"), &forbidden),
            Ok(dir(r"D:\OneDrive"))
        );
        assert_eq!(
            normalize_choice(&dir(r"D:\OneDrive\kuzukey\userdictionary"), &forbidden),
            Ok(dir(r"D:\OneDrive"))
        );
        assert_eq!(
            normalize_choice(&dir(r"D:\OneDrive"), &forbidden),
            Ok(dir(r"D:\OneDrive"))
        );
        // 絶対パスでない
        assert_eq!(
            normalize_choice(&dir("sync"), &forbidden),
            Err(FolderError::NotAbsolute)
        );
        assert_eq!(
            normalize_choice(&dir(r"D:\a\..\b"), &forbidden),
            Err(FolderError::NotAbsolute)
        );
        // KuzuKey の置き場の中、その親（置き場を含む）、導入先
        for place in [
            r"C:\Users\x\AppData\Roaming\KuzuKey",
            r"C:\Users\x\AppData\Roaming\KuzuKey\Sub",
            r"C:\users\x\appdata\local\kuzukey",
            r"C:\Program Files\KuzuKey",
            r"C:\Program Files\KuzuKey\x",
        ] {
            assert_eq!(
                normalize_choice(&dir(place), &forbidden),
                Err(FolderError::Forbidden),
                "{place}"
            );
        }
        // 兄弟のフォルダーは選べる
        assert!(
            normalize_choice(&dir(r"C:\Users\x\AppData\Roaming\KuzuKeyOther"), &forbidden).is_ok()
        );
        assert!(normalize_choice(&dir(r"C:\Users\x\Documents"), &forbidden).is_ok());
    }

    #[test]
    fn picking_an_existing_kuzukey_folder_uses_its_parent() {
        let root = tempfile::tempdir().unwrap();
        let shared = root.path().join("shared");
        let kuzukey = shared.join("kuzuKey");
        std::fs::create_dir_all(&kuzukey).unwrap();
        // 中に UserDictionary が無ければ、選んだとおり
        assert_eq!(normalize_choice(&kuzukey, &[]), Ok(kuzukey.clone()));
        std::fs::write(kuzukey.join("UserDictionary"), "x").unwrap();
        assert_eq!(normalize_choice(&kuzukey, &[]), Ok(kuzukey.clone()));
        std::fs::remove_file(kuzukey.join("UserDictionary")).unwrap();
        // 別の PC が作った置き場があれば、その上を元にする
        std::fs::create_dir(kuzukey.join("UserDictionary")).unwrap();
        assert_eq!(normalize_choice(&kuzukey, &[]), Ok(shared.clone()));
        // 上に直した場所も確かめる
        assert_eq!(
            normalize_choice(&kuzukey, std::slice::from_ref(&shared)),
            Err(FolderError::Forbidden)
        );
    }

    #[test]
    fn a_junction_below_the_choice_into_a_forbidden_folder_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let base = root.path().join("base");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&base).unwrap();
        let link = base.join("KuzuKey");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(&data)
            .output()
            .unwrap();
        assert!(made.status.success());
        // UserDictionary がまだ無くても、あっても、リンクの先で確かめる
        let forbidden = std::slice::from_ref(&data);
        let missing = check_location(&base, forbidden);
        std::fs::create_dir(data.join("UserDictionary")).unwrap();
        let existing = check_location(&base, forbidden);
        // 先にリンク自体だけを外す
        std::fs::remove_dir(&link).unwrap();
        assert_eq!(
            (missing, existing),
            (Err(FolderError::Forbidden), Err(FolderError::Forbidden))
        );
    }

    #[test]
    fn prepare_creates_only_the_two_levels_and_checks_writing() {
        let root = tempfile::tempdir().unwrap();
        let directory = prepare(root.path()).unwrap();
        assert_eq!(
            directory,
            root.path().join("KuzuKey").join("UserDictionary")
        );
        assert!(directory.is_dir());
        assert_eq!(
            std::fs::read_dir(&directory).unwrap().count(),
            0,
            "試し書きを残さない"
        );
        // フォルダー自体が無ければ作らない
        let missing = root.path().join("none").join("deep");
        assert_eq!(prepare(&missing), Err(FolderError::Missing));
        assert!(!root.path().join("none").exists());
        // 置き場の場所がファイルなら、作れない
        let blocked = tempfile::tempdir().unwrap();
        std::fs::write(blocked.path().join("KuzuKey"), "x").unwrap();
        assert_eq!(prepare(blocked.path()), Err(FolderError::Unwritable));
    }

    #[test]
    fn listing_takes_json_files_and_competing_copies_but_not_temporary_or_hidden_ones() {
        let root = tempfile::tempdir().unwrap();
        let directory = prepare(root.path()).unwrap();
        for name in [
            "aaaa.json",
            "aaaa-PCNAME.json",
            "aaaa (1).json",
            "UPPER.JSON",
            ".hidden.json",
            "~aaaa.json",
            "~aaaa.json.tmp",
            "notes.txt",
            "aaaa.json.tmp",
            ".json",
        ] {
            std::fs::write(directory.join(name), "{}").unwrap();
        }
        std::fs::create_dir_all(directory.join("folder.json")).unwrap();
        let names: Vec<_> = list(&directory)
            .unwrap()
            .into_iter()
            .map(|file| file.name)
            .collect();
        assert_eq!(
            names,
            [
                "UPPER.JSON",
                "aaaa (1).json",
                "aaaa-PCNAME.json",
                "aaaa.json"
            ]
        );
        // 置き場が無ければ空
        assert!(list(&root.path().join("nothing")).unwrap().is_empty());
        let listed = list(&directory).unwrap();
        assert_eq!(read(&directory, &listed[0]).unwrap().unwrap(), b"{}");
        // 上限を超えるファイルは読まない
        let huge = Listed {
            len: MAX_FILE_BYTES + 1,
            ..listed[0].clone()
        };
        assert_eq!(read(&directory, &huge).unwrap(), None);
        assert!(stat(&directory, "aaaa.json").is_some());
        assert!(stat(&directory, "folder.json").is_none());
    }
}
