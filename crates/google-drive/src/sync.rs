//! Google ドライブを使う同期の 1 回分。
//!
//! 手元の写し（`%LOCALAPPDATA%\KuzuKey\drive`）を同期フォルダーとして `run_once` に渡し、前にドライブから
//! 受け取り、後に自分のファイルを送る。通信は、ロックを持たずに行う。写しと索引を書くときは同期のロックを取り、
//! その中で接続が変わっていないことを確かめる（止めた後や、つなぎ直した後に、前の結果を混ぜない）。

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use user_dictionary_sync::folder;
use user_dictionary_sync::format::MAX_FILE_BYTES;
use user_dictionary_sync::run::{self, Context, Memory, Outcome};
use user_dictionary_sync::status::ErrorKind;
use user_dictionary_sync::store::{self, FileLock, Paths, RecordState};

use crate::drive::{Drive, Item};
use crate::token::{self, remove_if_exists};
use crate::Failure;

/// ファイル名の長さの上限（UTF-16）。一時ファイルの名前（`~` と `.tmp`）が付いても収まる長さ。
const MAX_NAME_UNITS: usize = 200;
/// 写しを消すときに、同期のロックを待つ時間。
const CLEAR_TIMEOUT: Duration = Duration::from_secs(30);

/// 写し（`run_once` に同期フォルダーの元として渡す）。
pub fn mirror_dir(paths: &Paths) -> PathBuf {
    paths.local_dir.join("drive")
}

pub fn index_path(paths: &Paths) -> PathBuf {
    paths.local_dir.join("drive_index.json")
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Entry {
    id: String,
    /// 最後に受け取ったか送った内容の md5。空なら、ドライブに同じ内容があるとはみなさない。
    md5: String,
    /// 一覧に見つからなかった（自分のファイルは、大きすぎて読めないときも）ので、送り直す。`md5` は残して、一覧に戻ったときに写しの未送信の内容を
    /// 上書きしないようにする。
    missing: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Index {
    connection: String,
    files: BTreeMap<String, Entry>,
}

pub(crate) fn md5_hex(bytes: &[u8]) -> String {
    Md5::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// ドライブのファイル名から写しのパスを作ってよいか。
fn is_safe_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.trim_end().to_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|device| {
        stem.strip_prefix(device)
            .is_some_and(|number| number.chars().count() == 1 && "0123456789¹²³".contains(number))
    });
    name.to_ascii_lowercase().ends_with(".json")
        && name.len() > ".json".len()
        && !name.starts_with(['.', '~'])
        && !name
            .chars()
            .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
        && name.encode_utf16().count() <= MAX_NAME_UNITS
        && !reserved
}

/// 一覧に、写しで使う名前を付ける。新しい順に並ぶので、同じ名前の 2 つ目からは番号を足す。
fn named(items: Vec<Item>) -> Vec<(String, Item)> {
    let mut taken = HashSet::new();
    let mut named = Vec::new();
    for item in items {
        if !is_safe_name(&item.name) {
            continue;
        }
        let mut name = item.name.clone();
        if !taken.insert(name.to_lowercase()) {
            let stem = &name[..name.len() - ".json".len()];
            name = format!("{stem} ({}).json", item.id);
            if !is_safe_name(&name) || !taken.insert(name.to_lowercase()) {
                continue;
            }
        }
        named.push((name, item));
    }
    named
}

/// ログに書いた失敗（同期がうまくいくまで、同じ失敗は書かない）。
static LOGGED: Mutex<Vec<Failure>> = Mutex::new(Vec::new());

/// まだ書いていない失敗なら、覚えて true。
fn first_time(logged: &mut Vec<Failure>, failure: Failure) -> bool {
    let first = !logged.contains(&failure);
    if first {
        logged.push(failure);
    }
    first
}

/// 失敗の種別（状態コードは数字）だけを残す。
fn report(failure: Failure) {
    let mut logged = LOGGED.lock().unwrap_or_else(PoisonError::into_inner);
    if first_time(&mut logged, failure) {
        shared::log_error!("Google Drive sync failed: {failure:?}");
    }
}

fn kind_of(failure: Failure) -> ErrorKind {
    report(failure);
    match failure {
        Failure::SignInRequired => ErrorKind::SignInRequired,
        Failure::StorageFull => ErrorKind::StorageFull,
        Failure::InvalidResponse | Failure::Unavailable | Failure::Status(_) => {
            ErrorKind::DriveUnavailable
        }
    }
}

fn fail(kind: ErrorKind) -> Outcome {
    Outcome {
        error: Some(kind),
        ..Outcome::default()
    }
}

/// 途中でやめる理由。
enum Stop {
    /// 接続が変わったか、ほかの同期がロックを持っている。
    Busy,
    Failed(ErrorKind),
}

impl From<Failure> for Stop {
    fn from(failure: Failure) -> Self {
        Stop::Failed(kind_of(failure))
    }
}

impl From<io::Error> for Stop {
    fn from(_: io::Error) -> Self {
        Stop::Failed(ErrorKind::Other)
    }
}

impl From<store::StoreError> for Stop {
    fn from(error: store::StoreError) -> Self {
        Stop::Failed(match error {
            store::StoreError::LockTimeout => ErrorKind::LockTimeout,
            store::StoreError::RecordNewer => ErrorKind::RecordNewer,
            _ => ErrorKind::Other,
        })
    }
}

/// 1 回分に要るもの。
pub struct Cycle<'a> {
    pub paths: &'a Paths,
    /// 接続の番号（設定の `drive_connection`）。
    pub connection: &'a str,
    /// 今の設定が、まだこの接続を使っているか。
    pub connected: &'a dyn Fn() -> bool,
    pub now: u64,
    pub computer: &'a str,
    pub app_version: &'a str,
}

impl Cycle<'_> {
    fn lock(&self) -> Result<FileLock, Stop> {
        let lock = store::try_acquire(&self.paths.sync_lock())?.ok_or(Stop::Busy)?;
        if !(self.connected)() {
            return Err(Stop::Busy);
        }
        Ok(lock)
    }

    fn save(&self, index: &Index) -> Result<(), Stop> {
        let json = serde_json::to_vec(index).map_err(io::Error::other)?;
        store::write_replacing(&index_path(self.paths), &json)?;
        Ok(())
    }

    fn own_name(&self) -> Result<String, Stop> {
        Ok(format!("{}.json", store::lock(self.paths)?.device_id()?))
    }

    /// 索引を読む。別の接続のものなら、写しと索引を作り直す。
    fn open(&self, memory: &mut Memory) -> Result<Index, Stop> {
        let _lock = self.lock()?;
        let saved: Option<Index> = std::fs::read(index_path(self.paths))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let directory = folder::sync_dir(&mirror_dir(self.paths));
        if let Some(index) = saved.filter(|index| index.connection == self.connection) {
            std::fs::create_dir_all(directory)?;
            return Ok(index);
        }
        clear_mirror(self.paths)?;
        // 前の置き場で見た記録と公開した記録は、ここでは使えない
        store::forget_folder(self.paths)?;
        memory.reset();
        std::fs::create_dir_all(directory)?;
        let index = Index {
            connection: self.connection.to_string(),
            ..Index::default()
        };
        self.save(&index)?;
        Ok(index)
    }

    /// 変わったファイルを写しに置き、消えたファイルを写しから消す。
    /// - returns: 読めなかったファイルの名前
    fn receive(
        &self,
        drive: &mut Drive,
        index: &mut Index,
        own_name: &str,
    ) -> Result<HashSet<String>, Stop> {
        let listed = named(drive.files()?);
        let directory = folder::sync_dir(&mirror_dir(self.paths));
        let before = index.clone();
        let mut unread = HashSet::new();
        let mut present = HashSet::new();
        for (name, item) in &listed {
            let size = item
                .size
                .as_deref()
                .and_then(|size| size.parse::<u64>().ok());
            present.insert(name.clone());
            // 大きすぎるファイルは待っても直らないので、読まずに飛ばす（写しの前の内容は残す）。
            // 自分のファイルは、同じファイルに送り直す
            if size.is_some_and(|size| size > MAX_FILE_BYTES) {
                if name == own_name {
                    let entry = index.files.entry(name.clone()).or_default();
                    entry.id.clone_from(&item.id);
                    entry.missing = true;
                }
                continue;
            }
            let path = directory.join(name);
            let known = index.files.get(name);
            let same = |md5: &str| known.is_some_and(|entry| entry.md5 == md5) && path.is_file();
            if item.md5.as_deref().is_some_and(same) {
                if let Some(entry) = index.files.get_mut(name) {
                    entry.id.clone_from(&item.id);
                    entry.missing = false;
                }
                continue;
            }
            let data = match drive.read(&item.id) {
                Ok(Some(data)) => data,
                // 一覧を得た後に消えた
                Ok(None) => {
                    present.remove(name);
                    continue;
                }
                Err(Failure::SignInRequired) => return Err(Failure::SignInRequired.into()),
                Err(failure) => {
                    report(failure);
                    unread.insert(name.clone());
                    continue;
                }
            };
            let md5 = md5_hex(&data);
            // 一覧が古いだけで、中身は知っているもののこともある。まだ送っていない手元の内容を消さない
            if !same(&md5) {
                let _lock = self.lock()?;
                store::write_replacing(&path, &data)?;
            }
            index.files.insert(
                name.clone(),
                Entry {
                    id: item.id.clone(),
                    md5,
                    missing: false,
                },
            );
        }

        let _lock = self.lock()?;
        for file in folder::list(&directory)? {
            if file.name != own_name && !present.contains(&file.name) {
                remove_if_exists(&directory.join(&file.name))?;
            }
        }
        index.files.retain(|name, entry| {
            if present.contains(name) {
                return true;
            }
            // 自分のファイルは番号を覚えて送り直す（検索にまだ出ないだけなら、同じファイルを書き直せる）
            entry.missing = true;
            name == own_name
        });
        if *index != before {
            self.save(index)?;
        }
        Ok(unread)
    }

    /// 写しの自分のファイルが、ドライブに送った内容と違えば送る。
    fn send(&self, drive: &mut Drive, index: &mut Index, own_name: &str) -> Result<(), Stop> {
        let directory = folder::sync_dir(&mirror_dir(self.paths));
        let data = {
            let _lock = self.lock()?;
            match std::fs::read(directory.join(own_name)) {
                Ok(data) => data,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(error.into()),
            }
        };
        let md5 = md5_hex(&data);
        let known = index.files.get(own_name);
        if known.is_some_and(|entry| entry.md5 == md5 && !entry.missing) {
            return Ok(());
        }
        // 送る直前に、接続が変わっていないことを確かめる
        if !(self.connected)() {
            return Err(Stop::Busy);
        }
        let id = drive.publish(own_name, &data, known.map(|entry| entry.id.as_str()))?;
        let _lock = self.lock()?;
        let entry = Entry {
            id,
            md5,
            missing: false,
        };
        index.files.insert(own_name.to_string(), entry);
        self.save(index)
    }

    fn run_steps(&self, drive: &mut Drive, memory: &mut Memory) -> Result<Outcome, Stop> {
        let mut index = self.open(memory)?;
        let own_name = self.own_name()?;
        let unread = self.receive(drive, &mut index, &own_name)?;
        // 自分のファイルを読まずに始めると、記録を忘れた後（つなぎ直し）は、次の回で端末 ID の衝突とみなされる
        if unread.contains(&own_name) {
            return Err(Stop::Failed(ErrorKind::DriveUnavailable));
        }
        if !unread.is_empty() {
            // 読まずに始めると（記録を作り直すときも）、他の端末で消した語が戻る
            let state = store::lock(self.paths)?.read_record_state()?;
            if !matches!(state, RecordState::Found(_)) {
                return Err(Stop::Failed(ErrorKind::DriveUnavailable));
            }
        }
        if !(self.connected)() {
            return Err(Stop::Busy);
        }
        let base = mirror_dir(self.paths);
        let context = Context {
            paths: self.paths,
            base: &base,
            now: self.now,
            computer: self.computer,
            app_version: self.app_version,
        };
        let mut outcome = run::run_once(&context, memory);
        if outcome.busy || outcome.error.is_some() {
            return Ok(outcome);
        }
        // 端末 ID が衝突すると、`run_once` が作り直している
        let sent = self.own_name().and_then(|own_name| {
            // 読めなかった自分の名前のファイルは、別の端末の内容かもしれないので、上書きしない
            if unread.contains(&own_name) {
                return Ok(());
            }
            self.send(drive, &mut index, &own_name)
        });
        match sent {
            Ok(()) => {}
            Err(Stop::Busy) => outcome.busy = true,
            // 辞書が変わったことは、呼び出し側に伝える
            Err(Stop::Failed(kind)) => outcome.error = Some(kind),
        }
        if !unread.is_empty() {
            outcome.error.get_or_insert(ErrorKind::DriveUnavailable);
        }
        Ok(outcome)
    }

    /// 同期を 1 回行う。失敗は `Outcome.error` に種別で返す。
    pub fn run(&self, drive: &mut Drive, memory: &mut Memory) -> Outcome {
        match self.run_steps(drive, memory) {
            Ok(outcome) => {
                if outcome.error.is_none() && !outcome.busy {
                    LOGGED
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .clear();
                }
                outcome
            }
            Err(Stop::Busy) => Outcome {
                busy: true,
                ..Outcome::default()
            },
            Err(Stop::Failed(kind)) => fail(kind),
        }
    }
}

/// 索引と写しを消す。片方が消せなくても、もう片方は試す。
fn clear_mirror(paths: &Paths) -> io::Result<()> {
    let index = remove_if_exists(&index_path(paths));
    let mirror = match std::fs::remove_dir_all(mirror_dir(paths)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    };
    index.and(mirror)
}

/// この PC に残した許可・写し・索引を消す。ドライブのファイルは残し、Google の許可も取り消さない
/// （取り消すと、同じアカウントのほかの端末の同期も止まる）。呼ぶ前に、設定の接続を外しておく。
///
/// # Errors
/// 消せないとき。どれかが消せなくても残りは試し、最初の失敗を返す。
pub fn forget(paths: &Paths) -> Result<(), store::StoreError> {
    let token = remove_if_exists(&token::path(paths));
    let mirror = store::acquire(&paths.sync_lock(), CLEAR_TIMEOUT)
        .and_then(|_lock| Ok(clear_mirror(paths)?));
    token?;
    mirror
}

/// つないでいないのに残っているものを消す。`unused` は同期のロックを取った後に呼び、つないでいなければ
/// ログインの保存を止めておく値を返す（`None` なら何もしない）。同期のロックを待つ間は、保存を止めない。
///
/// # Errors
/// 消せないとき。
pub fn forget_unused<G>(
    paths: &Paths,
    unused: impl FnOnce() -> Option<G>,
) -> Result<(), store::StoreError> {
    let _lock = store::acquire(&paths.sync_lock(), CLEAR_TIMEOUT)?;
    let Some(_guard) = unused() else {
        return Ok(());
    };
    let token = remove_if_exists(&token::path(paths));
    let mirror = clear_mirror(paths);
    token?;
    Ok(mirror?)
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
