//! 同期の状態表示（`%LOCALAPPDATA%\KuzuKey\dictionary_sync_status.json`）。server が書き、設定アプリが読む。
//!
//! 語・コメント・フォルダーのパスは入れない。エラーは種別だけで、画面が決まった文にする。

use serde::{Deserialize, Serialize};

use crate::store::{write_replacing_unsynced, Paths};

/// 同期が失敗した理由の種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// 同期フォルダーが無い（外した・消えた）。
    FolderMissing,
    /// 同期フォルダーの場所が使えない（絶対パスでない、KuzuKey の置き場の中など）。
    FolderInvalid,
    /// 同期フォルダーの中を調べられなかった。
    FolderUnavailable,
    /// 同期フォルダーに書けなかった。
    PublishFailed,
    /// この PC の辞書を、ほかの処理が使っていた。
    LockTimeout,
    /// この PC の辞書のファイルを読めない。
    DictionaryUnreadable,
    /// 同期の記録が、新しい版の KuzuKey のもの。
    RecordNewer,
    /// Google ドライブを使う許可が無いか、切れた。
    SignInRequired,
    /// Google ドライブにつながらない。
    DriveUnavailable,
    /// Google ドライブの空き容量が足りない。
    StorageFull,
    /// 自分の端末ファイルが読める上限（64 MiB）を超えるので、書かなかった。
    TooLarge,
    /// それ以外。
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// 最後の同期を始めた時刻（UNIX 時刻のミリ秒）。成功も失敗も。
    pub checked_at: u64,
    /// 最後に成功した同期を始めた時刻。0 はまだ無い。
    pub last_success_at: u64,
    /// 同期フォルダーで見つけた PC の数（この PC を含む）。
    pub devices: u32,
    pub error: Option<ErrorKind>,
    /// 新しい版の KuzuKey が書いた記録があり、使っていない。
    pub newer_version: bool,
    /// 1 日以上先の時刻の記録がある（PC の時計が進みすぎていたかもしれない）。
    pub future_stamp: bool,
}

pub fn read(paths: &Paths) -> Option<Status> {
    let bytes = std::fs::read(paths.status()).ok()?;
    serde_json::from_slice(shared::strip_bom(&bytes)).ok()
}

pub fn write(paths: &Paths, status: &Status) -> std::io::Result<()> {
    std::fs::create_dir_all(&paths.local_dir)?;
    let json = serde_json::to_string(status).map_err(std::io::Error::other)?;
    write_replacing_unsynced(&paths.status(), json.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips_and_old_files_still_load() {
        let directory = tempfile::tempdir().unwrap();
        let paths = Paths {
            data_dir: directory.path().join("data"),
            local_dir: directory.path().join("local"),
        };
        assert!(read(&paths).is_none());
        let status = Status {
            checked_at: 5,
            last_success_at: 4,
            devices: 2,
            error: Some(ErrorKind::PublishFailed),
            newer_version: true,
            future_stamp: true,
        };
        write(&paths, &status).unwrap();
        assert_eq!(read(&paths), Some(status));
        let json = std::fs::read_to_string(paths.status()).unwrap();
        assert!(json.contains(r#""error":"publish_failed""#));
        std::fs::write(paths.status(), r#"{"checked_at":9}"#).unwrap();
        assert_eq!(read(&paths).unwrap().checked_at, 9);
        for (name, kind) in [
            ("folder_missing", ErrorKind::FolderMissing),
            ("sign_in_required", ErrorKind::SignInRequired),
            ("drive_unavailable", ErrorKind::DriveUnavailable),
            ("storage_full", ErrorKind::StorageFull),
            ("too_large", ErrorKind::TooLarge),
        ] {
            std::fs::write(paths.status(), format!(r#"{{"error":"{name}"}}"#)).unwrap();
            assert_eq!(read(&paths).unwrap().error, Some(kind));
        }
        // 知らない種別（新しい版が書いた状態）は、状態が無いものとして扱う
        std::fs::write(paths.status(), r#"{"error":"from_the_future"}"#).unwrap();
        assert!(read(&paths).is_none());
    }
}
