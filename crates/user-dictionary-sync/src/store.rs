//! この PC のユーザー辞書（`user_dictionary.json`）と同期の記録（`user_dictionary_sync.json`）の読み書き。
//!
//! 設定アプリも server も、この 2 つは必ず書き込みのロック（`user_dictionary.lock`）の中で読み書きし、
//! 書く順は「`user_dictionary.json` → 同期の記録」。同期の記録がまだ無い（同期を一度も有効にしていない）
//! ときの編集は、これまでと同じに `user_dictionary.json` だけを書き、記録を作らない。

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use shared::user_dictionary::{UserDictionary, UserWord, MAX_ENTRIES};

use crate::format::{is_device_id, ParseError, SyncRecord};
use crate::model::{owned, AddSummary, EditError, Key};

/// 書き込みのロックを待つ時間。
pub const LOCK_TIMEOUT: Duration = Duration::from_secs(10);
const LOCK_POLL: Duration = Duration::from_millis(50);
const RENAME_ATTEMPTS: u32 = 3;
const RENAME_INTERVAL: Duration = Duration::from_millis(200);

/// この PC のファイルの置き場。テストでは一時フォルダーを渡す。
#[derive(Debug, Clone)]
pub struct Paths {
    /// `%APPDATA%\KuzuKey`
    pub data_dir: PathBuf,
    /// `%LOCALAPPDATA%\KuzuKey`
    pub local_dir: PathBuf,
}

impl Paths {
    pub fn from_env() -> Option<Paths> {
        let local = std::env::var_os("LOCALAPPDATA")?;
        Some(Paths {
            data_dir: shared::data_dir()?,
            local_dir: PathBuf::from(local).join("KuzuKey"),
        })
    }

    pub fn dictionary(&self) -> PathBuf {
        self.data_dir.join(shared::user_dictionary::FILENAME)
    }

    pub fn sync_record(&self) -> PathBuf {
        self.data_dir.join("user_dictionary_sync.json")
    }

    /// 壊れた同期の記録の退避先（1 世代だけ）。
    pub fn broken_record(&self) -> PathBuf {
        self.data_dir.join("user_dictionary_sync.json.broken")
    }

    pub fn write_lock(&self) -> PathBuf {
        self.data_dir.join("user_dictionary.lock")
    }

    pub fn device_id(&self) -> PathBuf {
        self.local_dir.join("device_id")
    }

    pub fn sync_lock(&self) -> PathBuf {
        self.local_dir.join("user_dictionary_sync.lock")
    }

    pub fn status(&self) -> PathBuf {
        self.local_dir.join("dictionary_sync_status.json")
    }
}

/// 読み書きできなかった理由。画面にそのまま出せる文で、語やパスは入らない。
#[derive(Debug)]
pub enum StoreError {
    LockTimeout,
    Io(io::Error),
    DictionaryUnreadable,
    /// 同期の記録が、この版より新しい形式。
    RecordNewer,
    /// 同期の記録が壊れている（同期が直すまで、編集しない）。
    RecordBroken,
    Edit(EditError),
    Invalid(&'static str),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::LockTimeout => formatter.write_str(
                "ほかの処理がユーザー辞書を使っているため、保存できませんでした。しばらくしてから、もう一度操作してください",
            ),
            StoreError::Io(error) => write!(
                formatter,
                "ユーザー辞書を読み書きできませんでした（{:?}）",
                error.kind()
            ),
            StoreError::DictionaryUnreadable => {
                formatter.write_str("ユーザー辞書のファイルを読めませんでした")
            }
            StoreError::RecordNewer => formatter.write_str(
                "同期の記録が新しい版の KuzuKey のものです。KuzuKey を更新してください",
            ),
            StoreError::RecordBroken => formatter.write_str(
                "同期の記録のファイルが壊れているため、編集できません。同期が有効なら、しばらくして自動で直ってから、もう一度操作してください。同期を止めているときは、「ほかの PC との同期」で同期を再開するか始めると直ります。直った後は、また止められます",
            ),
            StoreError::Edit(error) => error.fmt(formatter),
            StoreError::Invalid(reason) => formatter.write_str(reason),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> Self {
        StoreError::Io(error)
    }
}

impl From<EditError> for StoreError {
    fn from(error: EditError) -> Self {
        StoreError::Edit(error)
    }
}

/// 開いている間だけ持つファイルのロック（閉じると外れる）。
#[derive(Debug)]
pub struct FileLock {
    _file: File,
}

fn open_lock_file(path: &Path) -> io::Result<File> {
    if let Some(directory) = path.parent() {
        std::fs::create_dir_all(directory)?;
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

/// ロックを取る。取れなければ 50 ミリ秒おきに試し、`timeout` で諦める。
pub fn acquire(path: &Path, timeout: Duration) -> Result<FileLock, StoreError> {
    let file = open_lock_file(path)?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(FileLock { _file: file }),
            Err(TryLockError::WouldBlock) => {
                if start.elapsed() >= timeout {
                    return Err(StoreError::LockTimeout);
                }
                std::thread::sleep(LOCK_POLL);
            }
            Err(TryLockError::Error(error)) => return Err(StoreError::Io(error)),
        }
    }
}

/// 同期 1 回分のロックを 1 度だけ試す。ほかが同期していれば `None`。
pub fn try_acquire(path: &Path) -> Result<Option<FileLock>, StoreError> {
    let file = open_lock_file(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(FileLock { _file: file })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(StoreError::Io(error)),
    }
}

/// 同じフォルダーの一時ファイルに書いて確定させてから置き換える。置き換えは、読んでいる側などで失敗することが
/// あるので、200 ミリ秒おきに 3 回まで試す。失敗したときは一時ファイルを消す。
pub fn write_replacing(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace(path, bytes, true)
}

/// `write_replacing` と同じだが、ディスクへの確定に失敗しても置き換える。同期フォルダーへの公開と、
/// 失っても作り直せる状態の表示に使う。
pub fn write_replacing_unsynced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace(path, bytes, false)
}

fn replace(path: &Path, bytes: &[u8], sync_required: bool) -> io::Result<()> {
    let mut name = std::ffi::OsString::from("~");
    name.push(path.file_name().unwrap_or_default());
    name.push(".tmp");
    let temporary = path.with_file_name(name);
    shared::write_via_temporary(path, &temporary, bytes, sync_required, |from, to| {
        let mut result = std::fs::rename(from, to);
        for _ in 1..RENAME_ATTEMPTS {
            if result.is_ok() {
                break;
            }
            std::thread::sleep(RENAME_INTERVAL);
            result = std::fs::rename(from, to);
        }
        result
    })
}

/// ファイルの更新時刻（UNIX 時刻のナノ秒）。
pub fn modified_nanos(metadata: &std::fs::Metadata) -> Option<u64> {
    let elapsed = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(elapsed.as_nanos()).ok()
}

/// 今の時刻（UNIX 時刻のミリ秒）。
pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

fn random_device_id() -> io::Result<String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// 同期の記録の読み取り結果。
#[derive(Debug)]
pub enum RecordState {
    Missing,
    Broken,
    Found(Box<SyncRecord>),
}

/// 書き込みのロックを持っている間だけ使える、2 つのファイルと端末 ID の読み書き。
#[derive(Debug)]
pub struct WriteLock<'a> {
    paths: &'a Paths,
    _lock: FileLock,
}

/// 書き込みのロックを取る（最大 10 秒待つ）。
pub fn lock(paths: &Paths) -> Result<WriteLock<'_>, StoreError> {
    lock_within(paths, LOCK_TIMEOUT)
}

pub fn lock_within(paths: &Paths, timeout: Duration) -> Result<WriteLock<'_>, StoreError> {
    Ok(WriteLock {
        paths,
        _lock: acquire(&paths.write_lock(), timeout)?,
    })
}

impl WriteLock<'_> {
    /// `user_dictionary.json`。ファイルが無ければ `None`。壊れていれば `Err`。
    pub fn read_dictionary(&self) -> Result<Option<UserDictionary>, StoreError> {
        match std::fs::read(self.paths.dictionary()) {
            Ok(bytes) => UserDictionary::parse(&bytes)
                .map(Some)
                .ok_or(StoreError::DictionaryUnreadable),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(StoreError::Io(error)),
        }
    }

    /// 同期の記録。「無い」「壊れている」「ある」を区別する。新しい版の形式なら `Err`（古い版で上書きしない）。
    pub fn read_record_state(&self) -> Result<RecordState, StoreError> {
        let bytes = match std::fs::read(self.paths.sync_record()) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(RecordState::Missing)
            }
            Err(error) => return Err(StoreError::Io(error)),
        };
        // 直せない間は繰り返し読むので、ログは壊れた状態の続きにつき 1 回
        static REPORTED: AtomicBool = AtomicBool::new(false);
        match SyncRecord::parse(&bytes) {
            Ok(record) => {
                REPORTED.store(false, Ordering::Relaxed);
                Ok(RecordState::Found(Box::new(record)))
            }
            Err(ParseError::NewerVersion) => Err(StoreError::RecordNewer),
            Err(_) => {
                if !REPORTED.swap(true, Ordering::Relaxed) {
                    shared::log_error!("The user dictionary sync record is unreadable");
                }
                Ok(RecordState::Broken)
            }
        }
    }

    /// 同期の記録。無ければ `None`。壊れていれば `Err`（記録なしとして扱うと、墓石が失われて、
    /// 消した語が戻るため。壊れた記録は、同期が直す）。
    pub fn read_record(&self) -> Result<Option<SyncRecord>, StoreError> {
        match self.read_record_state()? {
            RecordState::Missing => Ok(None),
            RecordState::Broken => Err(StoreError::RecordBroken),
            RecordState::Found(record) => Ok(Some(*record)),
        }
    }

    /// 壊れた同期の記録を `.broken` に写して残す（前に残したものは置き換える。残すのは 1 世代だけ）。
    /// 元のファイルは、作り直した記録を書くまで動かさない（途中で止まっても、次の回でやり直せる）。
    pub fn quarantine_record(&self) -> Result<(), StoreError> {
        std::fs::copy(self.paths.sync_record(), self.paths.broken_record())?;
        Ok(())
    }

    pub fn write_dictionary(&self, dictionary: &UserDictionary) -> Result<(), StoreError> {
        std::fs::create_dir_all(&self.paths.data_dir)?;
        let json = serde_json::to_string_pretty(dictionary)
            .map_err(|error| StoreError::Io(io::Error::other(error)))?;
        write_replacing(&self.paths.dictionary(), json.as_bytes())?;
        Ok(())
    }

    pub fn write_record(&self, record: &SyncRecord) -> Result<(), StoreError> {
        std::fs::create_dir_all(&self.paths.data_dir)?;
        write_replacing(&self.paths.sync_record(), &record.to_bytes())?;
        Ok(())
    }

    /// 辞書、続いて記録を書く。記録を書けなければ、辞書を元に戻す（失敗と知らせた編集を残さない。
    /// 他の PC から取り込んだ語を、次の同期がこの PC の追加とみなして、消した語を戻すのも防ぐ）。
    pub fn write_both(
        &self,
        dictionary: &UserDictionary,
        record: &SyncRecord,
    ) -> Result<(), StoreError> {
        let path = self.paths.dictionary();
        let before = match std::fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(StoreError::Io(error)),
        };
        self.write_dictionary(dictionary)?;
        let written = self.write_record(record);
        if written.is_err() {
            let restored = match before {
                Some(bytes) => write_replacing(&path, &bytes),
                None => std::fs::remove_file(&path),
            };
            if let Err(error) = restored {
                shared::log_error!("Failed to restore the user dictionary: {:?}", error.kind());
            }
        }
        written
    }

    /// この PC の端末 ID。まだ無ければ、ここで 1 度だけ作る。
    pub fn device_id(&self) -> Result<String, StoreError> {
        match std::fs::read_to_string(self.paths.device_id()) {
            Ok(text) if is_device_id(text.trim()) => return Ok(text.trim().to_string()),
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::InvalidData
                ) => {}
            // 一時的に読めないだけなら、ID を変えない（別の PC が増えたことになる）
            Err(error) => return Err(StoreError::Io(error)),
        }
        self.replace_device_id()
    }

    /// 端末 ID を作り直す（ID の衝突を見つけたとき）。
    pub fn replace_device_id(&self) -> Result<String, StoreError> {
        let id = random_device_id()?;
        std::fs::create_dir_all(&self.paths.local_dir)?;
        write_replacing(&self.paths.device_id(), id.as_bytes())?;
        Ok(id)
    }
}

/// 設定アプリが一覧に出す辞書。ファイルが無ければ空。
pub fn read_dictionary(paths: &Paths) -> Result<UserDictionary, StoreError> {
    Ok(lock(paths)?.read_dictionary()?.unwrap_or_default())
}

/// `user_dictionary.json` の更新時刻（UNIX 時刻のナノ秒）。ファイルが無ければ 0。
pub fn dictionary_modified(paths: &Paths) -> u64 {
    std::fs::metadata(paths.dictionary())
        .ok()
        .and_then(|metadata| modified_nanos(&metadata))
        .unwrap_or(0)
}

/// 同期フォルダーを変えるとき、見た記録と公開した記録を空にする（新しいフォルダーで、全部を読み直して公開し直す）。
/// 同期の記録が無ければ何もしない。
pub fn forget_folder(paths: &Paths) -> Result<(), StoreError> {
    let lock = lock(paths)?;
    // 壊れた記録は、同期が直すときに、新しいフォルダーを見る（ここでは何もしない）
    if let RecordState::Found(mut record) = lock.read_record_state()? {
        record.seen.clear();
        record.published = None;
        lock.write_record(&record)?;
    }
    Ok(())
}

fn bump(record: &mut SyncRecord, local: bool) {
    record.revision += 1;
    if local {
        record.local_revision += 1;
    }
}

/// 同期の記録に入れていない語（`user_dictionary.json` にだけある語）を、この PC の追加として記録に入れる。
fn reconcile(record: &mut SyncRecord, device: &str, now: u64, words: &[UserWord]) {
    if record
        .state
        .reconcile(&mut record.clock, device, now, words)
        > 0
    {
        bump(record, true);
    }
}

/// 語を 1 つの操作として消し、足す（更新は両方）。結果の辞書を返す。同期の記録があれば記録を通し、
/// 無ければ `user_dictionary.json` の一覧だけを書き換える。
///
/// # Errors
/// 語が使えない・消す語が無い・すでに登録されている・上限・読み書きできないとき。何も書かない。
pub fn edit(
    paths: &Paths,
    now: u64,
    remove: Option<&UserWord>,
    add: Option<&UserWord>,
) -> Result<UserDictionary, StoreError> {
    let remove = remove
        .map(|word| word.sanitized().map_err(|_| EditError::NotRegistered))
        .transpose()?;
    let add = add
        .map(|word| word.sanitized().map_err(StoreError::Invalid))
        .transpose()?
        .map(|word| {
            // コメントだけの変更は、流された語のまま直す
            if remove.as_ref().map(Key::of) == Some(Key::of(&word)) {
                word
            } else {
                owned(word)
            }
        });
    let lock = lock(paths)?;
    let dictionary = lock.read_dictionary()?.unwrap_or_default();
    let Some(mut record) = lock.read_record()? else {
        let edited = edit_list(dictionary, remove.as_ref(), add.as_ref())?;
        lock.write_dictionary(&edited)?;
        return Ok(edited);
    };
    let device = lock.device_id()?;
    reconcile(&mut record, &device, now, &dictionary.entries);
    let changed = record.state.edit(
        &mut record.clock,
        &device,
        now,
        remove.as_ref(),
        add.as_ref(),
    )?;
    if changed {
        bump(&mut record, true);
    }
    let rebuilt = record.state.rebuild();
    lock.write_both(&rebuilt, &record)?;
    Ok(rebuilt)
}

/// 同期の記録が無いときの編集。今の語の位置は変えず、更新はその場で置き換え、新しい語は後ろに足す。
fn edit_list(
    mut dictionary: UserDictionary,
    remove: Option<&UserWord>,
    add: Option<&UserWord>,
) -> Result<UserDictionary, EditError> {
    let position = |dictionary: &UserDictionary, word: &UserWord| {
        let key = Key::of(word);
        dictionary
            .entries
            .iter()
            .position(|entry| Key::of(entry) == key)
    };
    let remove_index = match remove {
        Some(word) => Some(position(&dictionary, word).ok_or(EditError::NotRegistered)?),
        None => None,
    };
    if let Some(word) = add {
        let existing = position(&dictionary, word);
        if existing.is_some() && existing != remove_index {
            return Err(EditError::AlreadyRegistered);
        }
        if remove_index.is_none() && dictionary.entries.len() >= MAX_ENTRIES {
            return Err(EditError::LimitReached);
        }
    }
    match (remove_index, add) {
        (Some(index), Some(word)) => dictionary.entries[index] = word.clone(),
        (Some(index), None) => {
            dictionary.entries.remove(index);
        }
        (None, Some(word)) => dictionary.entries.push(word.clone()),
        (None, None) => {}
    }
    Ok(dictionary)
}

/// 語を足す（インポート・文書から追加）。すでにある語と、上限を超える語は足さない。
/// 足した語があるときだけ書く。
pub fn add_words(
    paths: &Paths,
    now: u64,
    words: &[UserWord],
) -> Result<(UserDictionary, AddSummary), StoreError> {
    let words: Vec<UserWord> = words
        .iter()
        .filter_map(|word| word.sanitized().ok())
        .map(owned)
        .collect();
    let lock = lock(paths)?;
    let mut dictionary = lock.read_dictionary()?.unwrap_or_default();
    let Some(mut record) = lock.read_record()? else {
        let mut seen: std::collections::HashSet<Key> =
            dictionary.entries.iter().map(Key::of).collect();
        let mut summary = AddSummary::default();
        for word in words {
            if !seen.insert(Key::of(&word)) {
                summary.already_registered += 1;
            } else if dictionary.entries.len() >= MAX_ENTRIES {
                summary.over_limit += 1;
            } else {
                dictionary.entries.push(word);
                summary.added += 1;
            }
        }
        if summary.added > 0 {
            lock.write_dictionary(&dictionary)?;
        }
        return Ok((dictionary, summary));
    };
    let device = lock.device_id()?;
    reconcile(&mut record, &device, now, &dictionary.entries);
    let summary = record
        .state
        .add_words(&mut record.clock, &device, now, &words);
    if summary.added > 0 {
        bump(&mut record, true);
    }
    let rebuilt = record.state.rebuild();
    lock.write_both(&rebuilt, &record)?;
    Ok((rebuilt, summary))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::SyncRecord;

    fn paths(directory: &tempfile::TempDir) -> Paths {
        Paths {
            data_dir: directory.path().join("data"),
            local_dir: directory.path().join("local"),
        }
    }

    fn word(reading: &str, word: &str, comment: &str) -> UserWord {
        UserWord {
            reading: reading.into(),
            word: word.into(),
            pos: "noun".into(),
            comment: comment.into(),
        }
    }

    fn start_sync(paths: &Paths, dictionary: &UserDictionary) {
        let lock = lock(paths).unwrap();
        let device = lock.device_id().unwrap();
        let mut record = SyncRecord::default();
        record
            .state
            .reconcile(&mut record.clock, &device, 1, &dictionary.entries);
        lock.write_record(&record).unwrap();
    }

    #[test]
    fn lock_waits_for_the_holder_and_times_out() {
        let directory = tempfile::tempdir().unwrap();
        let paths = paths(&directory);
        let held = lock(&paths).unwrap();
        let started = Instant::now();
        let error = lock_within(&paths, Duration::from_millis(200)).unwrap_err();
        assert!(matches!(error, StoreError::LockTimeout));
        assert!(started.elapsed() >= Duration::from_millis(200));
        // 持っている側が放せば、待っていた側が取れる
        let path = paths.write_lock();
        let waiter = std::thread::spawn(move || acquire(&path, Duration::from_secs(5)).is_ok());
        std::thread::sleep(Duration::from_millis(150));
        drop(held);
        assert!(waiter.join().unwrap());
        // 同期のロックは待たずに諦める
        let first = try_acquire(&paths.sync_lock()).unwrap();
        assert!(first.is_some());
        assert!(try_acquire(&paths.sync_lock()).unwrap().is_none());
        drop(first);
        assert!(try_acquire(&paths.sync_lock()).unwrap().is_some());
    }

    #[test]
    fn words_added_or_fixed_on_this_pc_lose_the_imported_mark() {
        let received = word("さとう", "佐藤", "連絡先から同期");
        let fixed = word("さとー", "佐藤", "連絡先から同期");
        for has_record in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let paths = paths(&directory);
            if has_record {
                start_sync(&paths, &UserDictionary::default());
            }
            let (dictionary, summary) =
                add_words(&paths, 1, std::slice::from_ref(&received)).unwrap();
            assert_eq!(summary.added, 1);
            assert_eq!(dictionary.entries, [word("さとう", "佐藤", "")]);
            let edited = edit(&paths, 2, Some(&received), Some(&fixed)).unwrap();
            assert_eq!(edited.entries, [word("さとー", "佐藤", "")]);
            if !has_record {
                // 後から同期を始めても残る
                start_sync(&paths, &edited);
                let record = lock(&paths).unwrap().read_record().unwrap().unwrap();
                assert_eq!(record.state.rebuild().entries, edited.entries);
            }
        }
    }

    #[test]
    fn without_a_sync_record_edits_only_touch_the_dictionary_file_and_keep_the_order() {
        let directory = tempfile::tempdir().unwrap();
        let paths = paths(&directory);
        let one = word("い", "伊", "");
        let two = word("あ", "亜", "");
        edit(&paths, 1, None, Some(&one)).unwrap();
        edit(&paths, 2, None, Some(&two)).unwrap();
        // 後ろに足され、順は変わらない
        let entries = read_dictionary(&paths).unwrap().entries;
        assert_eq!(entries, [one.clone(), two.clone()]);
        // 更新はその場で置き換える
        let updated = word("い", "伊", "メモ");
        let result = edit(&paths, 3, Some(&one), Some(&updated)).unwrap();
        assert_eq!(result.entries, [updated.clone(), two.clone()]);
        // 重複・存在しない語・上限外の入力
        assert!(matches!(
            edit(&paths, 4, None, Some(&two)),
            Err(StoreError::Edit(EditError::AlreadyRegistered))
        ));
        assert!(matches!(
            edit(&paths, 4, Some(&word("う", "宇", "")), None),
            Err(StoreError::Edit(EditError::NotRegistered))
        ));
        assert!(matches!(
            edit(&paths, 4, None, Some(&word("abc", "x", ""))),
            Err(StoreError::Invalid(_))
        ));
        // 同じキーへの更新（コメントだけ）と、別の語へのキー変更
        let renamed = word("あ", "阿", "");
        let result = edit(&paths, 5, Some(&two), Some(&renamed)).unwrap();
        assert_eq!(result.entries, [updated.clone(), renamed.clone()]);
        edit(&paths, 6, Some(&updated), None).unwrap();
        assert_eq!(read_dictionary(&paths).unwrap().entries, [renamed]);
        // 記録は作らない
        assert!(!paths.sync_record().exists());
        assert!(!paths.device_id().exists());
        // 足した語がなければ書かない
        let (_, summary) = add_words(&paths, 7, &[word("あ", "阿", "")]).unwrap();
        assert_eq!(summary.already_registered, 1);
        let (dictionary, summary) = add_words(
            &paths,
            8,
            &[
                word("か", "蚊", ""),
                word("か", "蚊", ""),
                word("x", "y", ""),
            ],
        )
        .unwrap();
        assert_eq!((summary.added, summary.already_registered), (1, 1));
        assert_eq!(dictionary.entries.len(), 2);
        assert!(!paths.sync_record().exists());
    }

    #[test]
    fn corrupt_dictionary_is_an_error_and_is_not_overwritten() {
        let directory = tempfile::tempdir().unwrap();
        let paths = paths(&directory);
        std::fs::create_dir_all(&paths.data_dir).unwrap();
        std::fs::write(paths.dictionary(), "{broken").unwrap();
        assert!(matches!(
            edit(&paths, 1, None, Some(&word("あ", "亜", ""))),
            Err(StoreError::DictionaryUnreadable)
        ));
        assert_eq!(
            std::fs::read_to_string(paths.dictionary()).unwrap(),
            "{broken"
        );
    }

    #[test]
    fn with_a_sync_record_edits_go_through_the_record_and_both_files_are_written() {
        let directory = tempfile::tempdir().unwrap();
        let paths = paths(&directory);
        // 同期を始める前から、辞書に 1 語ある
        let existing = UserDictionary {
            entries: vec![word("い", "伊", "元からある")],
        };
        lock(&paths).unwrap().write_dictionary(&existing).unwrap();
        start_sync(&paths, &UserDictionary::default());
        // 記録にまだ無い語（JSON にだけある語）も、編集のときに記録へ入る
        let result = edit(&paths, 100, None, Some(&word("あ", "亜", ""))).unwrap();
        let readings: Vec<_> = result.entries.iter().map(|w| w.reading.as_str()).collect();
        assert_eq!(readings, ["あ", "い"]);
        let guard = lock(&paths).unwrap();
        let record = guard.read_record().unwrap().unwrap();
        assert_eq!(record.state.live_count(), 2);
        assert!(record.local_revision >= 2);
        assert_eq!(guard.read_dictionary().unwrap().unwrap(), result);
        drop(guard);
        // 削除は墓石になり、JSON から消える。コメントだけの更新は、同じキーの新しい記録
        let result = edit(&paths, 200, Some(&word("い", "伊", "")), None).unwrap();
        assert_eq!(result.entries.len(), 1);
        edit(
            &paths,
            300,
            Some(&word("あ", "亜", "")),
            Some(&word("あ", "亜", "メモ")),
        )
        .unwrap();
        let guard = lock(&paths).unwrap();
        let record = guard.read_record().unwrap().unwrap();
        let tombstone = record.state.get(&Key::of(&word("い", "伊", ""))).unwrap();
        assert!(tombstone.deleted);
        assert_eq!(
            guard.read_dictionary().unwrap().unwrap().entries[0].comment,
            "メモ"
        );
        // 失敗した編集は、何も書かない
        let before = std::fs::read(paths.sync_record()).unwrap();
        drop(guard);
        assert!(edit(&paths, 400, Some(&word("う", "宇", "")), None).is_err());
        assert_eq!(std::fs::read(paths.sync_record()).unwrap(), before);
    }

    #[test]
    fn an_edit_whose_record_cannot_be_written_leaves_the_dictionary() {
        use std::os::windows::fs::OpenOptionsExt as _;

        let directory = tempfile::tempdir().unwrap();
        let paths = paths(&directory);
        let (a, b) = (word("あ", "亜", ""), word("い", "伊", ""));
        let dictionary = edit(&paths, 1, None, Some(&a)).unwrap();
        start_sync(&paths, &dictionary);
        // 読めるが、置き換えられない
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(paths.sync_record())
            .unwrap();
        let fails = || {
            assert!(edit(&paths, 2, None, Some(&b)).is_err());
            assert!(edit(&paths, 2, Some(&a), None).is_err());
            assert!(edit(&paths, 2, Some(&a), Some(&b)).is_err());
            assert!(add_words(&paths, 2, std::slice::from_ref(&b)).is_err());
        };
        let before = std::fs::read(paths.dictionary()).unwrap();
        fails();
        assert_eq!(std::fs::read(paths.dictionary()).unwrap(), before);
        // 辞書のファイルが無かったときは、作らない
        std::fs::remove_file(paths.dictionary()).unwrap();
        assert!(add_words(&paths, 2, std::slice::from_ref(&b)).is_err());
        assert!(!paths.dictionary().exists());
        drop(held);
        std::fs::write(paths.dictionary(), &before).unwrap();
        assert_eq!(edit(&paths, 3, None, Some(&b)).unwrap().entries.len(), 2);
    }

    #[test]
    fn device_id_is_created_once_and_can_be_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let paths = paths(&directory);
        let first = lock(&paths).unwrap().device_id().unwrap();
        assert!(is_device_id(&first));
        assert_eq!(lock(&paths).unwrap().device_id().unwrap(), first);
        let replaced = lock(&paths).unwrap().replace_device_id().unwrap();
        assert!(is_device_id(&replaced));
        assert_ne!(replaced, first);
        assert_eq!(lock(&paths).unwrap().device_id().unwrap(), replaced);
        // 壊れた ID のファイルは作り直す
        std::fs::write(paths.device_id(), "broken").unwrap();
        assert!(is_device_id(&lock(&paths).unwrap().device_id().unwrap()));
    }

    #[test]
    fn a_broken_record_blocks_editing_and_a_newer_one_does_too() {
        let directory = tempfile::tempdir().unwrap();
        let paths = paths(&directory);
        edit(&paths, 1, None, Some(&word("あ", "亜", ""))).unwrap();
        std::fs::write(paths.sync_record(), "{broken").unwrap();
        // 記録なしとは区別する（記録なしで編集すると、墓石が失われて、消した語が戻る）
        assert!(matches!(
            lock(&paths).unwrap().read_record_state().unwrap(),
            RecordState::Broken
        ));
        let before = std::fs::read(paths.dictionary()).unwrap();
        assert!(matches!(
            edit(&paths, 2, None, Some(&word("い", "伊", ""))),
            Err(StoreError::RecordBroken)
        ));
        // 同期を止めているときの直し方も案内する
        assert!(StoreError::RecordBroken
            .to_string()
            .contains("同期を再開するか始めると直ります"));
        assert!(matches!(
            add_words(&paths, 2, &[word("い", "伊", "")]),
            Err(StoreError::RecordBroken)
        ));
        // 辞書も記録も、書き換えない
        assert_eq!(std::fs::read(paths.dictionary()).unwrap(), before);
        assert_eq!(
            std::fs::read_to_string(paths.sync_record()).unwrap(),
            "{broken"
        );
        // フォルダーの変更は、壊れた記録に触れない
        forget_folder(&paths).unwrap();
        assert_eq!(
            std::fs::read_to_string(paths.sync_record()).unwrap(),
            "{broken"
        );
        // 退避は 1 世代だけ（前のものを置き換える）。元のファイルは動かさない
        lock(&paths).unwrap().quarantine_record().unwrap();
        assert!(paths.sync_record().exists());
        assert_eq!(
            std::fs::read_to_string(paths.broken_record()).unwrap(),
            "{broken"
        );
        std::fs::write(paths.sync_record(), "{broken2").unwrap();
        lock(&paths).unwrap().quarantine_record().unwrap();
        assert_eq!(
            std::fs::read_to_string(paths.broken_record()).unwrap(),
            "{broken2"
        );
        let newer = format!(
            r#"{{"format":"{}","version":2}}"#,
            crate::format::STATE_FORMAT
        );
        std::fs::write(paths.sync_record(), &newer).unwrap();
        assert!(matches!(
            edit(&paths, 2, None, Some(&word("い", "伊", ""))),
            Err(StoreError::RecordNewer)
        ));
        assert_eq!(std::fs::read_to_string(paths.sync_record()).unwrap(), newer);
        assert_eq!(read_dictionary(&paths).unwrap().entries.len(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn a_device_id_that_cannot_be_read_for_a_moment_is_kept() {
        use std::os::windows::fs::OpenOptionsExt;

        let directory = tempfile::tempdir().unwrap();
        let paths = paths(&directory);
        let id = lock(&paths).unwrap().device_id().unwrap();
        // 削除と改名だけを許して開く（読めないが、置き換えはできる）
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(4)
            .open(paths.device_id())
            .unwrap();
        assert!(lock(&paths).unwrap().device_id().is_err());
        drop(held);
        assert_eq!(lock(&paths).unwrap().device_id().unwrap(), id);
    }

    #[test]
    fn replacing_a_file_leaves_no_temporary() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("x.json");
        write_replacing(&target, b"one").unwrap();
        write_replacing(&target, b"two").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"two");
        assert!(!directory.path().join("~x.json.tmp").exists());
        // 置き換えられない（行き先がフォルダー）ときは、エラーを返して一時ファイルを残さない
        let blocked = directory.path().join("blocked");
        std::fs::create_dir_all(blocked.join("child")).unwrap();
        assert!(write_replacing(&blocked, b"x").is_err());
        assert!(!directory.path().join("~blocked.tmp").exists());
    }
}
