//! モデルの素性と置き場所、検証済みの印。
//!
//! 取得したファイルは SHA-256 を照合してから印（`.ok`）を書く。以後は印とファイルのサイズ・更新時刻が合えば
//! 信頼し、毎回はハッシュを取らない。

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 取得するファイル。
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub url: &'static str,
    pub file_name: &'static str,
    pub size: u64,
    /// 小文字の 16 進数。
    pub sha256: &'static str,
    /// 通信の失敗の後、続きから取り直すまでの最初の待ち時間（失敗が続くたびに 2 倍にする）。
    pub retry_wait: Duration,
}

/// tencent/Hy-MT3-1.8B-GGUF（Apache License 2.0）。リビジョンを固定する。
pub const MODEL: Spec = Spec {
    url: "https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF/resolve/02969629feae5b30a9c084179517a5de188f8862/Hy-MT3-1.8B-Q4_K_M.gguf",
    file_name: "Hy-MT3-1.8B-Q4_K_M.gguf",
    size: 1_348_432_160,
    sha256: "bae6e591103654ff43ef0de7d1492f6e6df1f955505f6bb2cc52e86fc399a942",
    retry_wait: Duration::from_secs(2),
};

/// 置き場所（`%LOCALAPPDATA%\KuzuKey\models`）。
pub fn directory() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|local| PathBuf::from(local).join("KuzuKey").join("models"))
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Marker {
    sha256: String,
    size: u64,
    /// 更新時刻（UNIX 時刻のナノ秒）
    modified: u64,
}

fn marker_path(spec: &Spec, directory: &Path) -> PathBuf {
    directory.join(format!("{}.ok", spec.file_name))
}

fn current(spec: &Spec, directory: &Path) -> io::Result<Marker> {
    let metadata = std::fs::metadata(directory.join(spec.file_name))?;
    let modified = metadata
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    Ok(Marker {
        sha256: spec.sha256.to_string(),
        size: metadata.len(),
        modified: modified.as_nanos() as u64,
    })
}

/// 検証済みのモデルがある。
pub fn is_trusted(spec: &Spec, directory: &Path) -> bool {
    let recorded = std::fs::read(marker_path(spec, directory))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Marker>(&bytes).ok());
    match (recorded, current(spec, directory)) {
        (Some(recorded), Ok(current)) => recorded == current && current.size == spec.size,
        _ => false,
    }
}

/// ハッシュを照合した直後に、印を書く。
pub fn trust(spec: &Spec, directory: &Path) -> io::Result<()> {
    let marker = serde_json::to_vec(&current(spec, directory)?).map_err(io::Error::other)?;
    let path = marker_path(spec, directory);
    shared::write_via_temporary(
        &path,
        &path.with_extension("ok.tmp"),
        &marker,
        true,
        |from, to| std::fs::rename(from, to),
    )
}

/// 印を消して、次にハッシュを取り直させる。
pub fn distrust(spec: &Spec, directory: &Path) {
    let _ = std::fs::remove_file(marker_path(spec, directory));
}

/// `file` の先頭から全体の SHA-256 が `spec` と同じか。`cancelled` が true を返したら `None`。
pub(crate) fn matches(
    spec: &Spec,
    file: &mut File,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<Option<bool>> {
    io::Seek::rewind(file)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        if cancelled() {
            return Ok(None);
        }
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    let hex: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(Some(hex == spec.sha256))
}
