use serde::{Deserialize, Serialize};

use crate::store::{write_replacing_unsynced, Paths};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    FolderMissing,
    FolderInvalid,
    FolderUnavailable,
    PublishFailed,
    LockTimeout,
    DictionaryUnreadable,
    RecordNewer,
    SignInRequired,
    DriveUnavailable,
    StorageFull,
    TooLarge,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    pub checked_at: u64,
    pub last_success_at: u64,
    pub devices: u32,
    pub error: Option<ErrorKind>,
    pub newer_version: bool,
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
        std::fs::write(paths.status(), r#"{"error":"from_the_future"}"#).unwrap();
        assert!(read(&paths).is_none());
    }
}
