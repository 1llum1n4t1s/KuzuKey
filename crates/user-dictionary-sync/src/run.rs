//! 同期 1 回分。server の専用スレッドが、起こされるたび（と 60 秒ごと）に呼ぶ。
//!
//! 流れ: (1) 同期のロックを試す (2) 列挙が前回と同じなら終わる (3) 変わったファイルをロックの外で読む
//! (4) 書き込みのロックの中で、辞書と同期の記録を読み、合成して書く (5) ロックの外で公開する
//! (6) 再びロックして公開済みを記録する。辞書が変わったら、呼び出し側が変換エンジンに読み直させる。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use crate::folder::{self, Listed};
use crate::format::{
    self, DeviceFile, ParseError, Published, Seen, SyncRecord, MAX_HISTORY, MAX_PENDING,
};
use crate::model::MAX_TOMBSTONES;
use crate::status::ErrorKind;
use crate::store::{self, modified_nanos, Paths, RecordState, StoreError, WriteLock};

/// 1 日（ミリ秒）。全読み直しと再公開の間隔、未来の刻印の警告の境。
pub const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// 自分のファイルを読めないときに、状態に出さずにやり直す回数（server の `BUSY_RETRIES` と同じ）。
const OWN_UNREADABLE_RETRIES: u32 = 3;

pub struct Context<'a> {
    pub paths: &'a Paths,
    /// 利用者が選んだフォルダー（`KuzuKey\UserDictionary` を付ける前）。
    pub base: &'a Path,
    /// 今の時刻（UNIX 時刻のミリ秒）。
    pub now: u64,
    pub computer: &'a str,
    pub app_version: &'a str,
}

/// 前の回で分かったこと。同じ状態なら、読まずに終えるために持つ。
#[derive(Debug, Default)]
pub struct Memory {
    folder: Option<PathBuf>,
    listing: Option<Vec<Listed>>,
    record_modified: Option<u64>,
    dictionary_modified: Option<u64>,
    last_full_read: u64,
    devices: u32,
    newer_version: bool,
    future_stamp: bool,
    /// 公開した記録が無いまま、自分のファイルを続けて読めなかった回数。
    own_unreadable: u32,
}

impl Memory {
    /// 全部忘れる（同期を止めたとき、次の回は全部読み直す）。
    pub fn reset(&mut self) {
        *self = Memory::default();
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// 別の同期が動いていた（または状況が変わった）ので、何もしなかった。すぐにやり直してよい。
    pub busy: bool,
    /// 列挙も同期の記録も前の回と同じで、何も読まなかった。
    pub unchanged: bool,
    /// `user_dictionary.json` を書き換えた。変換エンジンに読み直させる。
    pub dictionary_changed: bool,
    /// 自分のファイルを書いた。
    pub published: bool,
    /// 見つかった PC の数（この PC を含む）。
    pub devices: u32,
    pub newer_version: bool,
    pub future_stamp: bool,
    pub error: Option<ErrorKind>,
}

fn fail(kind: ErrorKind) -> Outcome {
    Outcome {
        error: Some(kind),
        ..Outcome::default()
    }
}

fn kind_of(error: &StoreError) -> ErrorKind {
    match error {
        StoreError::LockTimeout => ErrorKind::LockTimeout,
        StoreError::DictionaryUnreadable => ErrorKind::DictionaryUnreadable,
        StoreError::RecordNewer => ErrorKind::RecordNewer,
        _ => ErrorKind::Other,
    }
}

enum Load {
    File(Box<DeviceFile>),
    /// 使えないファイル（JSON でない・別の形式・大きすぎるなど）。大きさか更新時刻が変わるまで読み直さない。
    Unusable {
        newer: bool,
    },
    /// 読めなかった（開けないなど）。次の回で、もう一度読む。
    Retry,
}

struct Loaded {
    listed: Listed,
    result: Load,
}

fn load(directory: &Path, listed: &Listed) -> Loaded {
    let result = match folder::read(directory, listed) {
        Ok(Some(bytes)) => match format::parse_device_file(&bytes) {
            Ok(file) => Load::File(Box::new(file)),
            Err(ParseError::NewerVersion) => Load::Unusable { newer: true },
            Err(_) => Load::Unusable { newer: false },
        },
        Ok(None) => Load::Unusable { newer: false },
        Err(_) => Load::Retry,
    };
    Loaded {
        listed: listed.clone(),
        result,
    }
}

fn stat_key(seen: &Seen) -> (u64, u64) {
    (seen.len, seen.modified)
}

fn count_devices(seen: &BTreeMap<String, Seen>) -> u32 {
    let devices: HashSet<&str> = seen
        .values()
        .filter_map(|entry| entry.device.as_deref())
        .collect();
    u32::try_from(devices.len()).unwrap_or(u32::MAX)
}

/// 同期を 1 回行う。失敗は `Outcome.error` に種別で返す。
pub fn run_once(context: &Context<'_>, memory: &mut Memory) -> Outcome {
    let guard = match store::try_acquire(&context.paths.sync_lock()) {
        Ok(Some(guard)) => guard,
        Ok(None) => {
            return Outcome {
                busy: true,
                ..Outcome::default()
            }
        }
        Err(_) => return fail(ErrorKind::Other),
    };
    let outcome = run_locked(context, memory);
    drop(guard);
    outcome
}

#[allow(clippy::too_many_lines)]
fn run_locked(context: &Context<'_>, memory: &mut Memory) -> Outcome {
    let (paths, base, now) = (context.paths, context.base, context.now);
    if !base.is_dir() {
        return fail(ErrorKind::FolderMissing);
    }
    let directory = folder::sync_dir(base);
    // (2) 列挙が前回と同じで、同期の記録も前回から変わっていなければ、何もしない
    let listing = match folder::list(&directory) {
        Ok(listing) => listing,
        Err(_) => return fail(ErrorKind::FolderUnavailable),
    };
    let new_folder = memory.folder.as_deref() != Some(base);
    let day_passed =
        memory.last_full_read != 0 && now.saturating_sub(memory.last_full_read) >= DAY_MS;
    let full = new_folder || day_passed;
    // 辞書のファイルの更新時刻も見る（書き込みの途中で止まった編集を拾う）
    if !full
        && memory.listing.as_ref() == Some(&listing)
        && (memory.record_modified, memory.dictionary_modified) == modified_times(paths)
    {
        return Outcome {
            unchanged: true,
            devices: memory.devices,
            newer_version: memory.newer_version,
            future_stamp: memory.future_stamp,
            ..Outcome::default()
        };
    }

    // (3) 変わったファイルだけを、ロックの外で読む
    let prior = std::fs::read(paths.sync_record())
        .ok()
        .and_then(|bytes| SyncRecord::parse(&bytes).ok());
    let loaded: Vec<Loaded> = listing
        .iter()
        .filter(|listed| {
            full || prior
                .as_ref()
                .and_then(|record| record.seen.get(&listed.name))
                .map(stat_key)
                != Some((listed.len, listed.modified))
        })
        .map(|listed| load(&directory, listed))
        .collect();

    // (4) 書き込みのロックの中で、読んで、合成して、書く
    let lock = match store::lock(paths) {
        Ok(lock) => lock,
        Err(error) => return fail(kind_of(&error)),
    };
    let dictionary = match lock.read_dictionary() {
        Ok(dictionary) => dictionary,
        Err(error) => return fail(kind_of(&error)),
    };
    let mut device = match lock.device_id() {
        Ok(device) => device,
        Err(error) => return fail(kind_of(&error)),
    };
    let mut recovered = false;
    let existing = match lock.read_record_state() {
        Ok(RecordState::Missing) => None,
        Ok(RecordState::Found(record)) => Some(*record),
        // 壊れた記録を「記録なし」にすると、墓石が失われて、消した語が戻る。自分のファイルから作り直す
        Ok(RecordState::Broken) => match recover_record(&lock, &loaded, &listing, &device, now) {
            Recovery::Recovered(record) => {
                recovered = true;
                Some(*record)
            }
            Recovery::Fresh => None,
            Recovery::Retry => return wait_for_own_file(memory),
            Recovery::Failed(kind) => return fail(kind),
        },
        Err(error) => return fail(kind_of(&error)),
    };
    let first_join = existing.is_none();
    let mut record = existing.unwrap_or_default();
    // 読んでいないファイルが、記録にも無いなら（記録が途中で作り直された）、この回はやめる
    if has_unread(&listing, &loaded, &record.seen) {
        return retry_later(memory);
    }
    // 公開した記録が無いのに自分のファイルを読めなければ、公開しない。指紋を残さずに公開に進むと、公開も
    // 失敗したときに、次の回で前の自分のファイルを別の PC のものとみなす
    let own_name = format!("{device}.json");
    let own_unreadable = record.published.is_none()
        && loaded
            .iter()
            .any(|loaded| loaded.listed.name == own_name && matches!(loaded.result, Load::Retry));
    if own_unreadable {
        return wait_for_own_file(memory);
    }
    memory.own_unreadable = 0;

    let words = dictionary
        .as_ref()
        .map(|dictionary| dictionary.entries.clone())
        .unwrap_or_default();
    let seen_before = record.seen.clone();
    let mut dirty = first_join || recovered;

    // 記録が有れば、先に食い違いを解消する（この PC にだけある語は、この PC の追加）
    if !first_join {
        let added = record
            .state
            .reconcile(&mut record.clock, &device, now, &words);
        if added > 0 {
            record.revision += 1;
            record.local_revision += 1;
            dirty = true;
        }
    }
    let Taken {
        changed,
        collision,
        stale,
        retry,
        own,
    } = take_in(&mut record, &loaded, &own_name);
    dirty |= changed;
    // 初回合流は、他の PC の記録を先に取り込んでから、この PC の語を足す
    if first_join {
        let added = record
            .state
            .reconcile(&mut record.clock, &device, now, &words);
        if added > 0 {
            record.revision += 1;
            record.local_revision += 1;
        }
    }
    record
        .seen
        .retain(|name, _| listing.iter().any(|listed| listed.name == *name));
    if record.seen != seen_before {
        dirty = true;
    }
    if collision {
        shared::log_error!("The device id of this PC is used by another PC; making a new one");
        device = match lock.replace_device_id() {
            Ok(device) => device,
            Err(error) => return fail(kind_of(&error)),
        };
        record.published = None;
        record.own_extra.clear();
        dirty = true;
    }
    if record.state.prune_tombstones(MAX_TOMBSTONES) > 0 {
        dirty = true;
    }

    let rebuilt = record.state.rebuild();
    let dictionary_changed = rebuilt.entries != words;
    let future_stamp = record
        .state
        .max_stamp()
        .is_some_and(|stamp| stamp.at > now.saturating_add(DAY_MS));
    let newer_version = record.seen.values().any(|seen| seen.newer);

    // 公開するか。公開するなら、内容と、書いた後に記録する値を決める
    let own_name = format!("{device}.json");
    let (decision, digest) = decide_publish(
        &record,
        &own_name,
        || format::digest(&device, &record.state),
        now,
        day_passed,
        collision,
        stale,
    );
    let (local_revision, revision) = (record.local_revision, record.revision);
    let bytes = (decision == Decision::Write).then(|| {
        format::write_device_file(
            &device,
            context.computer,
            context.app_version,
            now,
            &record.state,
            &record.own_extra,
        )
    });
    let published = Published {
        digest,
        pending: Vec::new(),
        history: Vec::new(),
        at: now,
        local_revision,
        revision,
    };
    match decision {
        Decision::Write => {
            // 途中で止まっても、自分の公開を衝突と間違えないよう、先に書く内容の指紋を残す。
            // 公開が続けて途中で止まっても、フォルダーにあるのはどれかなので、新しい順に何個か覚える
            let mut pending = record.published.clone().unwrap_or_default();
            pending.pending.retain(|older| *older != published.digest);
            pending.pending.push(published.digest.clone());
            let excess = pending.pending.len().saturating_sub(MAX_PENDING);
            // 押し出す指紋も、置き場にある内容かもしれないので残す
            for older in pending.pending.drain(..excess) {
                remember(&mut pending.history, older);
            }
            // 書けない間も、置き場にある自分の内容の指紋は残す（保留から押し出されたり、公開した記録を
            // 忘れた後だったりしても、衝突と間違えない）
            if let Some(own) = own.filter(|own| !collision && *own != pending.digest) {
                remember(&mut pending.history, own);
            }
            record.published = Some(pending);
            dirty = true;
        }
        Decision::MarkPublished => {
            record.published = Some(succeed(record.published.take(), &published));
            dirty = true;
        }
        Decision::Skip => {}
    }

    let mut outcome = Outcome {
        dictionary_changed,
        devices: count_devices(&record.seen),
        newer_version,
        future_stamp,
        ..Outcome::default()
    };
    // 書く順は、user_dictionary.json、続いて同期の記録
    let written = match (dictionary_changed, dirty) {
        (true, true) => lock.write_both(&rebuilt, &record),
        (true, false) => lock.write_dictionary(&rebuilt),
        (false, true) => lock.write_record(&record),
        (false, false) => Ok(()),
    };
    if written.is_err() {
        outcome.error = Some(ErrorKind::Other);
        return outcome;
    }
    // 次の回と比べる更新時刻は、ロックを放す前に読む（放した後の編集を「変化なし」にしない）
    let mut times = modified_times(paths);
    drop(lock);

    // (5)(6) ロックの外で公開して、公開済みを記録する
    let mut own_stat = None;
    let mut confirmed = true;
    if let Some(bytes) = &bytes {
        match publish_and_confirm(paths, &directory, &device, bytes, &published) {
            Ok(sent) => {
                outcome.published = true;
                own_stat = sent.own_stat;
                match sent.confirmation {
                    Ok(Some(confirmation)) => {
                        outcome.devices = confirmation.devices;
                        // 公開している間の編集は、次の回で公開する
                        confirmed = !confirmation.edited;
                        // 辞書の更新時刻は、読んだときのものを残す（途中で止まった編集を次の回で拾う）
                        times.0 = confirmation.record_modified;
                    }
                    // 公開している間に、フォルダーの変更などで記録が変わっていた。次の回で読み直す
                    Ok(None) => confirmed = false,
                    Err(error) => outcome.error = Some(kind_of(&error)),
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::FileTooLarge => {
                outcome.error = Some(ErrorKind::TooLarge);
            }
            Err(_) => outcome.error = Some(ErrorKind::PublishFailed),
        }
    }

    // 読めないファイルがあっても、フォルダーと全部読んだ時刻は覚える。忘れると、毎回の全読みと公開し直しに
    // なる（読めなかったファイルは `seen` と合わないので、差分の読みでも試される）
    if outcome.error.is_none() && confirmed {
        memory.folder = Some(base.to_path_buf());
        if full {
            memory.last_full_read = now;
        }
    }
    // 次の回で、同じ状態なら読まずに終えられるように覚える
    if outcome.error.is_none() && !retry && confirmed {
        let mut remembered = listing;
        if let Some(stat) = own_stat {
            remembered.retain(|listed| listed.name != stat.name);
            remembered.push(stat);
            remembered.sort_by(|a, b| a.name.cmp(&b.name));
        }
        memory.listing = Some(remembered);
        (memory.record_modified, memory.dictionary_modified) = times;
        memory.devices = outcome.devices;
        memory.newer_version = newer_version;
        memory.future_stamp = future_stamp;
    } else {
        memory.listing = None;
    }
    outcome
}

/// 同期の記録と辞書のファイルの更新時刻。
fn modified_times(paths: &Paths) -> (Option<u64>, Option<u64>) {
    let modified = |path: PathBuf| {
        std::fs::metadata(path)
            .ok()
            .and_then(|metadata| modified_nanos(&metadata))
    };
    (modified(paths.sync_record()), modified(paths.dictionary()))
}

/// 読んだファイルを取り込んで分かったこと。
struct Taken {
    /// 見たファイルの他に、記録（合成した状態や見出しの項目）が変わった。
    changed: bool,
    /// 自分の名前のファイルを、別の PC が書いていた。
    collision: bool,
    /// 自分のファイルが、前に公開した内容に戻っていた。公開し直す。
    stale: bool,
    /// 読めなかったファイルがある。
    retry: bool,
    /// 読んだ自分のファイルの指紋。
    own: Option<String>,
}

/// 読んだファイルを記録に取り込む。
fn take_in(record: &mut SyncRecord, loaded: &[Loaded], own_name: &str) -> Taken {
    let mut taken = Taken {
        changed: false,
        collision: false,
        stale: false,
        retry: false,
        own: None,
    };
    let mut unusable = 0_usize;
    for loaded in loaded {
        let name = &loaded.listed.name;
        match &loaded.result {
            Load::File(file) => {
                if let Some(max) = file.state.max_stamp() {
                    record.clock.observe(max);
                }
                if record.state.merge(&file.state) {
                    record.revision += 1;
                    taken.changed = true;
                }
                record.seen.insert(
                    name.clone(),
                    Seen {
                        len: loaded.listed.len,
                        modified: loaded.listed.modified,
                        device: Some(file.device.clone()),
                        newer: false,
                    },
                );
                if name == own_name {
                    // 見出しの知らない項目は、公開し直すときも出す
                    if record.own_extra != file.extra {
                        record.own_extra.clone_from(&file.extra);
                        taken.changed = true;
                    }
                    // 自分の名前のファイルが、公開したことのない内容なら、同じ端末 ID の別の PC がある
                    let digest = format::digest(&file.device, &file.state);
                    if let Some(published) = &record.published {
                        if digest != published.digest {
                            if published.pending.contains(&digest)
                                || published.history.contains(&digest)
                            {
                                taken.stale = true;
                                // 書き直せるまで、次の回も読む（公開に失敗しても、古い内容を残さない）
                                if let Some(seen) = record.seen.get_mut(name) {
                                    seen.modified = 0;
                                }
                            } else {
                                taken.collision = true;
                            }
                        }
                    }
                    taken.own = Some(digest);
                }
            }
            Load::Unusable { newer } => {
                unusable += 1;
                record.seen.insert(
                    name.clone(),
                    Seen {
                        len: loaded.listed.len,
                        modified: loaded.listed.modified,
                        device: None,
                        newer: *newer,
                    },
                );
            }
            Load::Retry => taken.retry = true,
        }
    }
    if unusable > 0 {
        shared::log_error!("Skipped {unusable} unusable files in the user dictionary sync folder");
    }
    taken
}

#[derive(Debug, PartialEq, Eq)]
enum Decision {
    /// 公開しない。
    Skip,
    /// フォルダーにある内容と同じなので、書かずに公開済みにする。
    MarkPublished,
    /// 自分のファイルを書く。
    Write,
}

/// 公開するかを決める。`digest` は今の状態の指紋を作る（公開しないときは作らず、空を返す）。`stale` は、
/// 自分のファイルが前に公開した内容に戻っていたこと。
fn decide_publish(
    record: &SyncRecord,
    own_name: &str,
    digest: impl FnOnce() -> String,
    now: u64,
    day_passed: bool,
    collision: bool,
    stale: bool,
) -> (Decision, String) {
    // 自分のファイルが読めない（壊れている・読めなかった）ときは、無いときと同じに、公開し直す
    let own_listed = record
        .seen
        .get(own_name)
        .is_some_and(|seen| seen.device.is_some());
    let previous = record.published.as_ref();
    let due = previous.is_none_or(|published| {
        record.local_revision > published.local_revision
            || (record.revision > published.revision && now.saturating_sub(published.at) >= DAY_MS)
    });
    if !(due || day_passed || !own_listed || collision || stale) {
        return (Decision::Skip, String::new());
    }
    let digest = digest();
    let identical = previous.is_some_and(|published| published.digest == digest)
        && own_listed
        && !collision
        && !stale;
    let decision = if identical && !day_passed {
        Decision::MarkPublished
    } else {
        Decision::Write
    };
    (decision, digest)
}

/// 公開済みの記録を `next` に置き換える。前の指紋と保留は、以前の指紋として残す。
fn succeed(previous: Option<Published>, next: &Published) -> Published {
    let mut next = next.clone();
    let Some(previous) = previous else {
        return next;
    };
    let mut history = previous.history;
    for older in std::iter::once(previous.digest).chain(previous.pending) {
        if !older.is_empty() {
            remember(&mut history, older);
        }
    }
    history.retain(|kept| *kept != next.digest);
    next.history = history;
    next
}

/// 以前の指紋を、重複なく末尾に入れる。`MAX_HISTORY` を超えた分は古いものから落とす。
fn remember(history: &mut Vec<String>, digest: String) {
    history.retain(|kept| *kept != digest);
    history.push(digest);
    let excess = history.len().saturating_sub(MAX_HISTORY);
    history.drain(..excess);
}

/// 自分のファイルを書けた後に分かったこと。
struct Sent {
    own_stat: Option<Listed>,
    /// 公開済みの記録の結果（`confirm_published`）。
    confirmation: Result<Option<Confirmation>, StoreError>,
}

/// ロックの外で公開して、公開済みを記録する。書けなければ、記録せずに失敗を返す（次の回でやり直す）。
fn publish_and_confirm(
    paths: &Paths,
    directory: &Path,
    device: &str,
    bytes: &[u8],
    published: &Published,
) -> std::io::Result<Sent> {
    folder::publish(directory, device, bytes)?;
    let own_stat = folder::stat(directory, &format!("{device}.json"));
    #[cfg(test)]
    tests::before_confirm();
    let confirmation = confirm_published(paths, published, device, own_stat.as_ref());
    Ok(Sent {
        own_stat,
        confirmation,
    })
}

/// 列挙にあるのに、読んでもおらず、記録の `seen` にも（同じ大きさと更新時刻で）無いファイルがあるか。
/// あるなら、読んでから記録を読むまでの間に記録が変わっているので、この回はやめる。
fn has_unread(listing: &[Listed], loaded: &[Loaded], seen: &BTreeMap<String, Seen>) -> bool {
    let attempted: HashSet<&str> = loaded
        .iter()
        .map(|loaded| loaded.listed.name.as_str())
        .collect();
    listing.iter().any(|listed| {
        !attempted.contains(listed.name.as_str())
            && seen.get(&listed.name).map(stat_key) != Some((listed.len, listed.modified))
    })
}

/// 何もせずに、すぐやり直してよい結果を返す。次の回は、前の回と同じ状態とみなさない。
fn retry_later(memory: &mut Memory) -> Outcome {
    memory.listing = None;
    Outcome {
        busy: true,
        ..Outcome::default()
    }
}

/// 自分のファイルを読めるまで何も変えない。やり直し（busy）の回は画面の状態が変わらないので、続くなら
/// 失敗にして知らせる。
fn wait_for_own_file(memory: &mut Memory) -> Outcome {
    memory.own_unreadable = memory.own_unreadable.saturating_add(1);
    let outcome = retry_later(memory);
    if memory.own_unreadable > OWN_UNREADABLE_RETRIES {
        fail(ErrorKind::Other)
    } else {
        outcome
    }
}

enum Recovery {
    /// 自分のファイルを元に作り直した記録。
    Recovered(Box<SyncRecord>),
    /// 元にできる自分のファイルが無い。記録なしと同じに、初回合流から始める。
    Fresh,
    /// 自分のファイルを読めなかった。何も変えず、次の回でやり直す。
    Retry,
    Failed(ErrorKind),
}

/// 壊れた同期の記録を、フォルダーの自分のファイル（`<端末 ID>.json`）を元に作り直す。壊れた記録は
/// `.broken` に写して残す（1 世代だけ）。元の場所には、作り直した記録を書くまで残す。
fn recover_record(
    lock: &WriteLock<'_>,
    loaded: &[Loaded],
    listing: &[Listed],
    device: &str,
    now: u64,
) -> Recovery {
    let own_name = format!("{device}.json");
    let source = if listing.iter().any(|listed| listed.name == own_name) {
        match loaded.iter().find(|loaded| loaded.listed.name == own_name) {
            // 記録が壊れたのは、読んだ後。次の回で、全部読み直す
            None => return Recovery::Retry,
            Some(loaded) => match &loaded.result {
                Load::File(file) if file.device == device => Some(file),
                Load::File(_) | Load::Unusable { .. } => None,
                Load::Retry => return Recovery::Retry,
            },
        }
    } else {
        None
    };
    if let Err(error) = lock.quarantine_record() {
        return Recovery::Failed(kind_of(&error));
    }
    shared::log_error!("Rebuilding the broken user dictionary sync record");
    let Some(file) = source else {
        return Recovery::Fresh;
    };
    let mut record = SyncRecord {
        state: file.state.clone(),
        own_extra: file.extra.clone(),
        published: Some(Published {
            digest: format::digest(device, &file.state),
            at: now,
            ..Published::default()
        }),
        ..SyncRecord::default()
    };
    if let Some(max) = file.state.max_stamp() {
        record.clock.observe(max);
    }
    Recovery::Recovered(Box::new(record))
}

/// 公開できたことを記録する。記録の `published` が、この公開の前に書いた保留（`pending`）に今の指紋を
/// 含むときだけ書く（フォルダーの変更などで記録が変わっていれば、前のフォルダーへの公開を済みにしない）。
/// 公開している間の編集があっても、公開した分は記録して、`edited` で知らせる。
fn confirm_published(
    paths: &Paths,
    published: &Published,
    device: &str,
    own_stat: Option<&Listed>,
) -> Result<Option<Confirmation>, StoreError> {
    let lock = store::lock(paths)?;
    let RecordState::Found(mut current) = lock.read_record_state()? else {
        return Ok(None);
    };
    if !current
        .published
        .as_ref()
        .is_some_and(|pending| pending.pending.contains(&published.digest))
    {
        return Ok(None);
    }
    let edited = current.local_revision != published.local_revision;
    current.published = Some(succeed(current.published.take(), published));
    if let Some(stat) = own_stat {
        current.seen.insert(
            format!("{device}.json"),
            Seen {
                len: stat.len,
                modified: stat.modified,
                device: Some(device.to_string()),
                newer: false,
            },
        );
    }
    lock.write_record(&current)?;
    Ok(Some(Confirmation {
        devices: count_devices(&current.seen),
        edited,
        record_modified: modified_times(paths).0,
    }))
}

/// 公開済みを記録できたときに分かったこと。
#[derive(Debug)]
struct Confirmation {
    devices: u32,
    /// 公開している間に、この PC の辞書が編集された。
    edited: bool,
    /// ロックの中で読んだ、同期の記録の更新時刻。
    record_modified: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{write_device_file, STATE_FORMAT};
    use crate::model::{Clock, State};
    use shared::user_dictionary::UserWord;

    const OTHER: &str = "0123456789abcdef0123456789abcdef";

    thread_local! {
        /// 公開した後、公開済みを記録する前に 1 回だけ行う操作。
        static BEFORE_CONFIRM: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = Default::default();
    }

    pub(super) fn before_confirm() {
        if let Some(operation) = BEFORE_CONFIRM.take() {
            operation();
        }
    }

    #[test]
    fn an_edit_made_while_publishing_is_published_in_the_next_run() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        let paths = Paths {
            data_dir: pc.paths.data_dir.clone(),
            local_dir: pc.paths.local_dir.clone(),
        };
        BEFORE_CONFIRM.set(Some(Box::new(move || {
            store::edit(&paths, 1150, None, Some(&word("い", "伊", ""))).unwrap();
        })));
        assert!(pc.sync(base.path(), 1100).published);
        let outcome = pc.sync(base.path(), 1200);
        assert!(outcome.published && !outcome.unchanged);
        let file =
            format::parse_device_file(&std::fs::read(own_file(&pc, base.path())).unwrap()).unwrap();
        assert_eq!(file.state.live_count(), 2);
        assert!(pc.sync(base.path(), 1300).unchanged);
    }

    #[test]
    fn an_edit_interrupted_while_publishing_is_published_in_the_next_run() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        let paths = Paths {
            data_dir: pc.paths.data_dir.clone(),
            local_dir: pc.paths.local_dir.clone(),
        };
        // 辞書を書いた後、同期の記録を書く前に止まった編集
        BEFORE_CONFIRM.set(Some(Box::new(move || {
            let lock = store::lock(&paths).unwrap();
            let mut dictionary = lock.read_dictionary().unwrap().unwrap();
            dictionary.entries.push(word("い", "伊", ""));
            lock.write_dictionary(&dictionary).unwrap();
        })));
        assert!(pc.sync(base.path(), 1100).published);
        assert!(pc.sync(base.path(), 1200).published);
        let file =
            format::parse_device_file(&std::fs::read(own_file(&pc, base.path())).unwrap()).unwrap();
        assert_eq!(file.state.live_count(), 2);
        assert!(pc.sync(base.path(), 1300).unchanged);
    }

    /// 1 台の PC（自分用の保存先と同期の状態を持つ）。
    struct Pc {
        _directory: tempfile::TempDir,
        paths: Paths,
        memory: Memory,
    }

    fn word(reading: &str, word: &str, comment: &str) -> UserWord {
        UserWord {
            reading: reading.into(),
            word: word.into(),
            pos: "noun".into(),
            comment: comment.into(),
        }
    }

    impl Pc {
        fn new() -> Pc {
            let directory = tempfile::tempdir().unwrap();
            let paths = Paths {
                data_dir: directory.path().join("data"),
                local_dir: directory.path().join("local"),
            };
            Pc {
                _directory: directory,
                paths,
                memory: Memory::default(),
            }
        }

        fn with_device(device: &str) -> Pc {
            let pc = Pc::new();
            std::fs::create_dir_all(&pc.paths.local_dir).unwrap();
            std::fs::write(pc.paths.device_id(), device).unwrap();
            pc
        }

        fn sync(&mut self, base: &Path, now: u64) -> Outcome {
            let context = Context {
                paths: &self.paths,
                base,
                now,
                computer: "TEST-PC",
                app_version: "1.0.7",
            };
            run_once(&context, &mut self.memory)
        }

        fn add(&self, now: u64, reading: &str, text: &str, comment: &str) {
            store::edit(&self.paths, now, None, Some(&word(reading, text, comment))).unwrap();
        }

        fn remove(&self, now: u64, reading: &str, text: &str) {
            store::edit(&self.paths, now, Some(&word(reading, text, "")), None).unwrap();
        }

        fn set_comment(&self, now: u64, reading: &str, text: &str, comment: &str) {
            store::edit(
                &self.paths,
                now,
                Some(&word(reading, text, "")),
                Some(&word(reading, text, comment)),
            )
            .unwrap();
        }

        fn words(&self) -> Vec<(String, String, String)> {
            store::read_dictionary(&self.paths)
                .unwrap()
                .entries
                .into_iter()
                .map(|w| (w.reading, w.word, w.comment))
                .collect()
        }

        fn device(&self) -> String {
            std::fs::read_to_string(self.paths.device_id()).unwrap()
        }

        fn record(&self) -> Option<SyncRecord> {
            store::lock(&self.paths).unwrap().read_record().unwrap()
        }
    }

    fn entry(reading: &str, text: &str, comment: &str) -> (String, String, String) {
        (reading.into(), text.into(), comment.into())
    }

    fn folder() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn adds_and_deletes_reach_the_other_pc_and_converge() {
        let base = folder();
        let (mut first, mut second) = (Pc::new(), Pc::new());
        // 2 台とも、空の辞書で同期を始める
        assert!(first.sync(base.path(), 1000).error.is_none());
        assert!(second.sync(base.path(), 1100).error.is_none());
        assert!(first.record().is_some() && second.record().is_some());
        // 1 台目の追加が、2 台目に届く
        first.add(2000, "あ", "亜", "メモ");
        first.add(2100, "い", "伊", "");
        let outcome = first.sync(base.path(), 2200);
        assert!(outcome.published && outcome.error.is_none());
        let outcome = second.sync(base.path(), 2300);
        assert!(outcome.dictionary_changed);
        assert_eq!(
            second.words(),
            [entry("あ", "亜", "メモ"), entry("い", "伊", "")]
        );
        // 2 台目の削除が、1 台目に届く
        second.remove(3000, "あ", "亜");
        second.sync(base.path(), 3100);
        let outcome = first.sync(base.path(), 3200);
        assert!(outcome.dictionary_changed);
        assert_eq!(first.words(), [entry("い", "伊", "")]);
        assert_eq!(first.words(), second.words());
        // 見つかった PC は 2 台
        assert_eq!(outcome.devices, 2);
    }

    #[test]
    fn a_word_taken_in_without_its_record_does_not_undo_a_later_delete() {
        use std::os::windows::fs::OpenOptionsExt as _;

        let base = folder();
        let (mut first, mut second) = (Pc::new(), Pc::new());
        first.sync(base.path(), 1000);
        second.sync(base.path(), 1100);
        first.add(2000, "あ", "亜", "");
        first.sync(base.path(), 2100);
        // 読めるが、置き換えられない
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(second.paths.sync_record())
            .unwrap();
        assert!(second.sync(base.path(), 2200).error.is_some());
        drop(held);
        first.remove(3000, "あ", "亜");
        first.sync(base.path(), 3100);
        second.sync(base.path(), 3200);
        first.sync(base.path(), 3300);
        assert!(second.words().is_empty() && first.words().is_empty());
    }

    #[test]
    fn concurrent_comment_changes_converge_to_the_later_one() {
        let base = folder();
        let (mut first, mut second) = (Pc::new(), Pc::new());
        first.add(1000, "あ", "亜", "元");
        first.sync(base.path(), 1100);
        second.sync(base.path(), 1200);
        assert_eq!(second.words(), [entry("あ", "亜", "元")]);
        // 同時に別のコメントへ変える（オフラインの間）
        first.set_comment(2000, "あ", "亜", "一台目");
        second.set_comment(2500, "あ", "亜", "二台目");
        first.sync(base.path(), 3000);
        second.sync(base.path(), 3100);
        first.sync(base.path(), 3200);
        second.sync(base.path(), 3300);
        assert_eq!(first.words(), [entry("あ", "亜", "二台目")]);
        assert_eq!(second.words(), first.words());
    }

    #[test]
    fn first_join_merges_this_pcs_words_into_the_other_pcs_records() {
        let base = folder();
        let mut first = Pc::new();
        first.add(1000, "あ", "亜", "他の PC のコメント");
        first.add(1000, "い", "伊", "");
        first.sync(base.path(), 1100);
        first.sync(base.path(), 1200);
        // 2 台目は、同期を始める前から辞書を持っている
        let mut second = Pc::new();
        second.add(500, "あ", "亜", "この PC のコメント");
        second.add(500, "う", "宇", "");
        assert!(second.record().is_none());
        let outcome = second.sync(base.path(), 2000);
        assert!(outcome.published && outcome.dictionary_changed);
        // 同じ語は他の PC の記録のまま、無い語は足され、他の PC の語も入る
        assert_eq!(
            second.words(),
            [
                entry("あ", "亜", "他の PC のコメント"),
                entry("い", "伊", ""),
                entry("う", "宇", ""),
            ]
        );
        first.sync(base.path(), 3000);
        assert_eq!(first.words(), second.words());
    }

    #[test]
    fn a_missing_folder_makes_no_record_and_no_device_id() {
        let mut pc = Pc::new();
        pc.add(1, "あ", "亜", "");
        let missing = pc.paths.data_dir.join("no-such-folder");
        let outcome = pc.sync(&missing, 10);
        assert_eq!(outcome.error, Some(ErrorKind::FolderMissing));
        assert!(pc.record().is_none());
        assert!(!pc.paths.device_id().exists());
        assert_eq!(pc.words(), [entry("あ", "亜", "")]);
    }

    #[test]
    fn a_folder_that_cannot_be_listed_makes_no_record_and_no_device_id() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1, "あ", "亜", "");
        // 置き場の場所にファイルがあって、フォルダーとして調べられない
        let directory = folder::sync_dir(base.path());
        std::fs::create_dir_all(directory.parent().unwrap()).unwrap();
        std::fs::write(&directory, "not a folder").unwrap();
        let outcome = pc.sync(base.path(), 10);
        assert_eq!(outcome.error, Some(ErrorKind::FolderUnavailable));
        assert!(pc.record().is_none());
        assert!(!pc.paths.device_id().exists());
        assert_eq!(pc.words(), [entry("あ", "亜", "")]);
    }

    #[test]
    fn competing_copies_are_merged_and_temporary_files_are_ignored() {
        let base = folder();
        let mut pc = Pc::new();
        pc.sync(base.path(), 1000);
        let directory = folder::sync_dir(base.path());
        let mut state = State::new();
        let mut clock = Clock::default();
        state.add_words(&mut clock, OTHER, 1500, &[word("う", "宇", "コピー")]);
        let bytes = write_device_file(OTHER, "PC-2", "1.0.7", 1500, &state, &BTreeMap::new());
        // 競合コピー（名前は端末 ID と違う）は、ヘッダーが正しければ合わせる
        std::fs::write(directory.join(format!("{OTHER} (1).json")), &bytes).unwrap();
        // 一時ファイルと隠しファイルは読まない
        let mut ignored = State::new();
        ignored.add_words(&mut clock, OTHER, 1600, &[word("え", "絵", "")]);
        let ignored_bytes = write_device_file(OTHER, "PC-3", "1", 1600, &ignored, &BTreeMap::new());
        for name in [
            format!("~{OTHER}.json"),
            format!("~{OTHER}.json.tmp"),
            ".x.json".to_string(),
        ] {
            std::fs::write(directory.join(name), &ignored_bytes).unwrap();
        }
        let outcome = pc.sync(base.path(), 2000);
        assert!(outcome.dictionary_changed);
        assert_eq!(pc.words(), [entry("う", "宇", "コピー")]);
        assert_eq!(outcome.devices, 2);
    }

    #[test]
    fn a_half_written_file_is_read_again_when_it_changes() {
        let base = folder();
        let mut pc = Pc::new();
        pc.sync(base.path(), 1000);
        let directory = folder::sync_dir(base.path());
        let mut state = State::new();
        let mut clock = Clock::default();
        state.add_words(&mut clock, OTHER, 1500, &[word("う", "宇", "")]);
        let bytes = write_device_file(OTHER, "PC-2", "1.0.7", 1500, &state, &BTreeMap::new());
        let path = directory.join(format!("{OTHER}.json"));
        std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
        let outcome = pc.sync(base.path(), 2000);
        assert!(outcome.error.is_none() && !outcome.dictionary_changed);
        assert!(pc.words().is_empty());
        // 同じ状態では、読み直さない
        assert!(pc.sync(base.path(), 2100).unchanged);
        // 書き終わった（大きさが変わった）ら、読み直して取り込む
        std::fs::write(&path, &bytes).unwrap();
        let outcome = pc.sync(base.path(), 3000);
        assert!(outcome.dictionary_changed);
        assert_eq!(pc.words(), [entry("う", "宇", "")]);
    }

    #[test]
    fn nothing_is_read_or_written_when_nothing_changed() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        let first = pc.sync(base.path(), 1100);
        assert!(first.published);
        let directory = folder::sync_dir(base.path());
        let own = directory.join(format!("{}.json", pc.device()));
        let before_file = std::fs::read(&own).unwrap();
        let before_record = std::fs::read(pc.paths.sync_record()).unwrap();
        let before_dictionary = std::fs::read(pc.paths.dictionary()).unwrap();
        let second = pc.sync(base.path(), 2000);
        assert!(second.unchanged && !second.published && !second.dictionary_changed);
        assert_eq!(second.devices, 1);
        assert_eq!(std::fs::read(&own).unwrap(), before_file);
        assert_eq!(
            std::fs::read(pc.paths.sync_record()).unwrap(),
            before_record
        );
        assert_eq!(
            std::fs::read(pc.paths.dictionary()).unwrap(),
            before_dictionary
        );
        // 設定アプリでの編集（同期の記録の更新）があれば、次の回で公開する
        pc.add(3000, "い", "伊", "");
        let third = pc.sync(base.path(), 3100);
        assert!(third.published && !third.unchanged);
        assert_ne!(std::fs::read(&own).unwrap(), before_file);
        // 別の同期が動いていれば、飛ばす
        let busy = store::try_acquire(&pc.paths.sync_lock()).unwrap().unwrap();
        assert!(pc.sync(base.path(), 4000).busy);
        drop(busy);
    }

    #[test]
    fn a_failed_publish_is_not_recorded_and_is_retried() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        let directory = folder::sync_dir(base.path());
        std::fs::create_dir_all(&directory).unwrap();
        // 自分のファイルの場所がフォルダーで、置き換えられない
        // （端末 ID は最初の同期で決まるので、決めておく）
        let device = store::lock(&pc.paths).unwrap().device_id().unwrap();
        let blocked = directory.join(format!("{device}.json"));
        std::fs::create_dir_all(blocked.join("child")).unwrap();
        let outcome = pc.sync(base.path(), 2000);
        assert_eq!(outcome.error, Some(ErrorKind::PublishFailed));
        assert!(!outcome.published);
        let record = pc.record().unwrap();
        let published = record.published.unwrap();
        assert_eq!(published.digest, "");
        assert_eq!(published.pending.len(), 1);
        assert_eq!(
            std::fs::read_dir(&directory).unwrap().count(),
            1,
            "一時ファイルを残さない"
        );
        // 書けるようになれば、次の回で公開済みになる
        std::fs::remove_dir_all(&blocked).unwrap();
        let outcome = pc.sync(base.path(), 3000);
        assert!(outcome.published && outcome.error.is_none());
        let published = pc.record().unwrap().published.unwrap();
        assert!(published.pending.is_empty());
        assert!(!published.digest.is_empty());
        assert!(blocked.is_file());
    }

    #[test]
    fn a_device_id_collision_is_detected_and_the_id_is_remade() {
        let base = folder();
        let shared_id = "11111111111111111111111111111111";
        let (mut first, mut second) = (Pc::with_device(shared_id), Pc::with_device(shared_id));
        first.add(1000, "あ", "亜", "");
        second.add(1000, "い", "伊", "");
        first.sync(base.path(), 1100);
        // 2 台目が同じ名前のファイルを上書きする（2 台目の記録は、自分の名前のファイルとして 1 台目の語も取り込む）
        let outcome = second.sync(base.path(), 1200);
        assert!(outcome.published);
        // 1 台目は、自分のファイルが変わっているので衝突とみなし、中身を合わせて ID を作り直す
        let outcome = first.sync(base.path(), 2000);
        assert!(outcome.error.is_none());
        assert_ne!(first.device(), shared_id);
        assert_eq!(second.device(), shared_id);
        assert!(outcome.published);
        assert_eq!(
            first.words(),
            [entry("あ", "亜", ""), entry("い", "伊", "")]
        );
        // 2 台目にも 1 台目の新しいファイルが届く
        second.sync(base.path(), 3000);
        assert_eq!(second.words(), first.words());
        let files = folder::list(&folder::sync_dir(base.path())).unwrap();
        assert_eq!(files.len(), 2);
    }

    #[test]
    fn a_word_written_only_to_the_dictionary_file_before_a_crash_is_recovered() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        // user_dictionary.json だけ書いて落ちた状態（同期の記録には無い語）
        {
            let lock = store::lock(&pc.paths).unwrap();
            let mut dictionary = lock.read_dictionary().unwrap().unwrap();
            dictionary.entries.push(word("い", "伊", "落ちる前"));
            lock.write_dictionary(&dictionary).unwrap();
        }
        let outcome = pc.sync(base.path(), 2000);
        assert!(outcome.published && outcome.error.is_none());
        let record = pc.record().unwrap();
        assert_eq!(record.state.live_count(), 2);
        // 他の PC にも届く
        let mut other = Pc::new();
        other.sync(base.path(), 3000);
        assert_eq!(
            other.words(),
            [entry("あ", "亜", ""), entry("い", "伊", "落ちる前")]
        );
        // 同期の記録にだけある語は、辞書のファイルから消えていても戻る（削除は推測しない）
        {
            let lock = store::lock(&pc.paths).unwrap();
            let mut dictionary = lock.read_dictionary().unwrap().unwrap();
            dictionary.entries.retain(|w| w.reading != "あ");
            lock.write_dictionary(&dictionary).unwrap();
        }
        let outcome = pc.sync(base.path(), 4000);
        assert!(outcome.dictionary_changed);
        assert_eq!(pc.words().len(), 2);
    }

    #[test]
    fn changing_the_folder_clears_what_was_seen_and_published() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        let record = pc.record().unwrap();
        assert!(record.published.is_some() && !record.seen.is_empty());
        store::forget_folder(&pc.paths).unwrap();
        let record = pc.record().unwrap();
        assert!(record.published.is_none() && record.seen.is_empty());
        assert_eq!(record.state.live_count(), 1);
        // 新しいフォルダーには、全部を公開し直す
        let next = folder();
        let outcome = pc.sync(next.path(), 2000);
        assert!(outcome.published);
        assert_eq!(
            folder::list(&folder::sync_dir(next.path())).unwrap().len(),
            1
        );
        // 記録が無いときは何もしない
        let nobody = Pc::new();
        store::forget_folder(&nobody.paths).unwrap();
        assert!(nobody.record().is_none());
    }

    #[test]
    fn unusable_files_are_skipped_and_a_newer_format_is_reported() {
        let base = folder();
        let mut pc = Pc::new();
        pc.sync(base.path(), 1000);
        let directory = folder::sync_dir(base.path());
        std::fs::write(directory.join("broken.json"), "{not json").unwrap();
        std::fs::write(
            directory.join("newer.json"),
            format!(
                r#"{{"format":"{}","version":2,"records":"x"}}"#,
                format::DEVICE_FORMAT
            ),
        )
        .unwrap();
        std::fs::write(
            directory.join("state.json"),
            format!(r#"{{"format":"{STATE_FORMAT}","version":1}}"#),
        )
        .unwrap();
        let outcome = pc.sync(base.path(), 2000);
        assert!(outcome.error.is_none());
        assert!(outcome.newer_version);
        assert_eq!(outcome.devices, 1);
        // 次の回は、変わっていなければ読み直さない
        let again = pc.sync(base.path(), 3000);
        assert!(again.unchanged && again.newer_version);
    }

    fn own_file(pc: &Pc, base: &Path) -> PathBuf {
        folder::sync_dir(base).join(format!("{}.json", pc.device()))
    }

    #[test]
    fn a_broken_sync_record_is_rebuilt_from_the_own_file() {
        let base = folder();
        let (mut pc, mut other) = (Pc::new(), Pc::new());
        pc.add(1000, "あ", "亜", "メモ");
        pc.add(1000, "い", "伊", "");
        pc.sync(base.path(), 1100);
        // 他の PC は、い が生きているうちのファイルを置く
        other.sync(base.path(), 1200);
        assert_eq!(other.words().len(), 2);
        // この PC は い を消して公開する（墓石が、自分のファイルに入る）
        pc.remove(2000, "い", "伊");
        assert!(pc.sync(base.path(), 2100).published);
        let before = pc.record().unwrap();
        let tombstone = before
            .state
            .get(&crate::model::Key::of(&word("い", "伊", "")))
            .unwrap()
            .clone();
        assert!(tombstone.deleted);
        // 記録が壊れる
        std::fs::write(pc.paths.sync_record(), "{broken").unwrap();
        let outcome = pc.sync(base.path(), 3000);
        assert!(outcome.error.is_none(), "{:?}", outcome.error);
        // 退避して残し、記録は作り直されている
        assert_eq!(
            std::fs::read_to_string(pc.paths.broken_record()).unwrap(),
            "{broken"
        );
        let after = pc.record().unwrap();
        // 墓石も刻印もそのまま。公開した内容と同じなので、公開し直さない
        assert_eq!(
            after
                .state
                .get(&crate::model::Key::of(&word("い", "伊", ""))),
            Some(&tombstone)
        );
        assert_eq!(
            after
                .state
                .get(&crate::model::Key::of(&word("あ", "亜", "メモ"))),
            before
                .state
                .get(&crate::model::Key::of(&word("あ", "亜", "メモ")))
        );
        assert!(!outcome.published);
        assert_eq!(pc.words(), [entry("あ", "亜", "メモ")]);
        // 古いファイルの い（他の PC）に、墓石が負けない
        other.sync(base.path(), 3100);
        assert_eq!(other.words(), [entry("あ", "亜", "メモ")]);
        // 壊れている間に、辞書のファイルだけにある語（落ちた編集）は、この PC の追加として入る
        {
            let lock = store::lock(&pc.paths).unwrap();
            let mut dictionary = lock.read_dictionary().unwrap().unwrap();
            dictionary.entries.push(word("う", "宇", ""));
            lock.write_dictionary(&dictionary).unwrap();
        }
        std::fs::write(pc.paths.sync_record(), "{broken again").unwrap();
        let outcome = pc.sync(base.path(), 4000);
        assert!(outcome.error.is_none() && outcome.published);
        // 退避は 1 世代だけ
        assert_eq!(
            std::fs::read_to_string(pc.paths.broken_record()).unwrap(),
            "{broken again"
        );
        assert_eq!(pc.words().len(), 2);
        other.sync(base.path(), 4100);
        assert_eq!(other.words(), pc.words());
    }

    #[test]
    fn a_broken_sync_record_without_an_own_file_joins_again_and_keeps_the_dictionary() {
        let base = folder();
        let (mut pc, mut other) = (Pc::new(), Pc::new());
        other.add(500, "か", "蚊", "");
        other.sync(base.path(), 600);
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        std::fs::remove_file(own_file(&pc, base.path())).unwrap();
        std::fs::write(pc.paths.sync_record(), "{broken").unwrap();
        let outcome = pc.sync(base.path(), 2000);
        assert!(outcome.error.is_none() && outcome.published);
        assert!(pc.paths.broken_record().exists());
        assert_eq!(pc.words().len(), 2);
        assert!(own_file(&pc, base.path()).is_file());
        // 自分のファイルを読めないとき（読めなかった）は、何もせず次の回でやり直す
        std::fs::write(pc.paths.sync_record(), "{broken").unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let exclusive = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(own_file(&pc, base.path()))
                .unwrap();
            let outcome = pc.sync(base.path(), 3000);
            assert!(outcome.busy);
            assert_eq!(
                std::fs::read_to_string(pc.paths.sync_record()).unwrap(),
                "{broken"
            );
            drop(exclusive);
            let outcome = pc.sync(base.path(), 3100);
            assert!(outcome.error.is_none() && !outcome.busy);
            assert!(pc.record().is_some());
        }
    }

    #[test]
    fn a_publish_that_stopped_before_it_was_recorded_is_not_a_collision() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        let device = pc.device();
        let on_disk = format::digest(&device, &pc.record().unwrap().state);
        let set_published = |pc: &Pc, pending: Vec<String>| {
            let lock = store::lock(&pc.paths).unwrap();
            let mut record = lock.read_record().unwrap().unwrap();
            record.published = Some(Published {
                digest: "older".into(),
                pending,
                ..Published::default()
            });
            lock.write_record(&record).unwrap();
        };
        // フォルダーにあるのは、保留の 2 つのうち古いほう（新しい公開は、書く前に止まった）
        pc.memory.reset();
        set_published(&pc, vec![on_disk.clone(), "newer".into()]);
        let outcome = pc.sync(base.path(), 2000);
        assert!(outcome.error.is_none());
        assert_eq!(pc.device(), device, "衝突とみなさない");
        // 保留に無い内容なら、別の PC が書いたとみなす
        pc.memory.reset();
        set_published(&pc, vec!["other".into(), "newer".into()]);
        pc.sync(base.path(), 3000);
        assert_ne!(pc.device(), device);
    }

    #[test]
    fn an_older_version_of_the_own_file_is_published_again() {
        use std::os::windows::fs::OpenOptionsExt as _;

        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        let device = pc.device();
        let older = std::fs::read(own_file(&pc, base.path())).unwrap();
        pc.add(2000, "い", "伊", "");
        pc.sync(base.path(), 2100);
        // クラウドが前の版に戻した。最初の公開は、置き換えられずに失敗する
        std::fs::write(own_file(&pc, base.path()), &older).unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(own_file(&pc, base.path()))
            .unwrap();
        assert_eq!(
            pc.sync(base.path(), 3000).error,
            Some(ErrorKind::PublishFailed)
        );
        drop(held);
        let outcome = pc.sync(base.path(), 3100);
        assert!(outcome.error.is_none() && outcome.published);
        assert_eq!(pc.device(), device, "衝突とみなさない");
        let file =
            format::parse_device_file(&std::fs::read(own_file(&pc, base.path())).unwrap()).unwrap();
        assert_eq!(file.state.live_count(), 2);
        assert!(pc.sync(base.path(), 3200).unchanged);
    }

    #[test]
    fn a_broken_clock_saved_by_an_older_version_is_repaired() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        let mut other = Pc::new();
        other.sync(base.path(), 1200);
        {
            let lock = store::lock(&pc.paths).unwrap();
            let mut record = lock.read_record().unwrap().unwrap();
            record.clock = Clock {
                at: format::MAX_STAMP_AT,
                seq: format::MAX_STAMP_SEQ,
            };
            lock.write_record(&record).unwrap();
        }
        pc.remove(2000, "あ", "亜");
        pc.sync(base.path(), 2100);
        other.sync(base.path(), 2200);
        pc.memory.reset();
        pc.sync(base.path(), 2300);
        assert!(pc.words().is_empty() && other.words().is_empty());
    }

    #[test]
    fn an_own_file_over_the_limit_is_not_written() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        let before = std::fs::read(own_file(&pc, base.path())).unwrap();
        {
            let lock = store::lock(&pc.paths).unwrap();
            let mut record = lock.read_record().unwrap().unwrap();
            // 見出しに持ち回る項目で、上限を超えさせる
            let big = "x".repeat(format::MAX_FILE_BYTES as usize);
            record.own_extra.insert("big".into(), big.into());
            lock.write_record(&record).unwrap();
        }
        // 編集は止めない
        pc.add(2000, "い", "伊", "");
        let outcome = pc.sync(base.path(), 2100);
        assert_eq!(outcome.error, Some(ErrorKind::TooLarge));
        assert!(!outcome.published);
        assert_eq!(std::fs::read(own_file(&pc, base.path())).unwrap(), before);
        assert_eq!(pc.words().len(), 2);
    }

    /// 読めるが置き換えられないように、自分のファイルを開いたままにする。
    fn hold_own_file(pc: &Pc, base: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt as _;

        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(own_file(pc, base))
            .unwrap()
    }

    #[test]
    fn publish_failures_after_forgetting_the_folder_keep_the_device_id() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        let device = pc.device();
        pc.add(2000, "い", "伊", "");
        store::forget_folder(&pc.paths).unwrap();
        // フォルダーの変更やつなぎ直しの後は、公開できるまで毎回全部読む
        pc.memory.reset();
        let held = hold_own_file(&pc, base.path());
        for now in [2100, 2200] {
            assert_eq!(
                pc.sync(base.path(), now).error,
                Some(ErrorKind::PublishFailed)
            );
            assert_eq!(pc.device(), device, "衝突とみなさない");
        }
        drop(held);
        assert!(pc.sync(base.path(), 2300).published);
        assert_eq!(pc.device(), device);
        // 公開したことのない内容は、今までどおり別の PC とみなす
        let bytes = write_device_file(&device, "PC", "1", 1, &State::new(), &BTreeMap::new());
        std::fs::write(own_file(&pc, base.path()), bytes).unwrap();
        pc.sync(base.path(), 3000);
        assert_ne!(pc.device(), device);
    }

    #[test]
    fn an_unconfirmed_publish_is_remembered_beyond_the_pending_limit() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        let device = pc.device();
        // 公開は成功し、確定の前に止まった
        {
            let on_disk = format::digest(&device, &pc.record().unwrap().state);
            let lock = store::lock(&pc.paths).unwrap();
            let mut record = lock.read_record().unwrap().unwrap();
            record.published = Some(Published {
                digest: "older".into(),
                pending: vec![on_disk],
                ..Published::default()
            });
            lock.write_record(&record).unwrap();
        }
        pc.memory.reset();
        let held = hold_own_file(&pc, base.path());
        for round in 0..(MAX_PENDING as u64 + 3) {
            pc.add(2000 + round, "い", &format!("伊{round}"), "");
            assert_eq!(
                pc.sync(base.path(), 3000 + round).error,
                Some(ErrorKind::PublishFailed)
            );
            assert_eq!(pc.device(), device, "衝突とみなさない");
        }
        drop(held);
    }

    /// 読むことも置き換えることもできないように、自分のファイルを開いたままにする。
    fn lock_own_file(pc: &Pc, base: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt as _;

        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(own_file(pc, base))
            .unwrap()
    }

    #[test]
    fn an_unreadable_own_file_after_forgetting_the_folder_is_not_published_over() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        let device = pc.device();
        pc.add(2000, "い", "伊", "");
        store::forget_folder(&pc.paths).unwrap();
        pc.memory.reset();
        let held = lock_own_file(&pc, base.path());
        // 少しの間はすぐやり直し、続くなら画面に出す
        for now in [2100, 2200, 2300] {
            let outcome = pc.sync(base.path(), now);
            assert!(outcome.busy && outcome.error.is_none());
        }
        for now in [2400, 2500] {
            let outcome = pc.sync(base.path(), now);
            assert!(!outcome.busy);
            assert_eq!(outcome.error, Some(ErrorKind::Other));
        }
        drop(held);
        let outcome = pc.sync(base.path(), 2600);
        assert!(outcome.published && outcome.error.is_none());
        assert_eq!(pc.device(), device, "衝突とみなさない");
        let bytes = write_device_file(&device, "PC", "1", 1, &State::new(), &BTreeMap::new());
        std::fs::write(own_file(&pc, base.path()), bytes).unwrap();
        pc.sync(base.path(), 3000);
        assert_ne!(pc.device(), device);
    }

    #[test]
    fn an_unreadable_own_file_while_rebuilding_the_record_is_reported() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        std::fs::write(pc.paths.sync_record(), "{broken").unwrap();
        pc.memory.reset();
        let held = lock_own_file(&pc, base.path());
        for now in [2100, 2200, 2300] {
            assert!(pc.sync(base.path(), now).busy);
        }
        assert_eq!(pc.sync(base.path(), 2400).error, Some(ErrorKind::Other));
        drop(held);
        assert!(pc.sync(base.path(), 2500).error.is_none());
    }

    #[test]
    fn a_pending_digest_survives_edits_while_the_own_file_is_unreadable() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        let device = pc.device();
        // 公開は成功し、確定の前に止まった
        {
            let on_disk = format::digest(&device, &pc.record().unwrap().state);
            let lock = store::lock(&pc.paths).unwrap();
            let mut record = lock.read_record().unwrap().unwrap();
            record.published = Some(Published {
                digest: "older".into(),
                pending: vec![on_disk],
                ..Published::default()
            });
            lock.write_record(&record).unwrap();
        }
        pc.memory.reset();
        let held = lock_own_file(&pc, base.path());
        for round in 0..(MAX_PENDING as u64 + 3) {
            pc.add(2000 + round, "い", &format!("伊{round}"), "");
            assert_eq!(
                pc.sync(base.path(), 3000 + round).error,
                Some(ErrorKind::PublishFailed)
            );
        }
        drop(held);
        assert!(pc.sync(base.path(), 4000).published);
        assert_eq!(pc.device(), device, "衝突とみなさない");
    }

    #[test]
    fn pending_digests_are_kept_in_order_and_limited() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        let directory = folder::sync_dir(base.path());
        std::fs::create_dir_all(&directory).unwrap();
        let device = store::lock(&pc.paths).unwrap().device_id().unwrap();
        let blocked = directory.join(format!("{device}.json"));
        std::fs::create_dir_all(blocked.join("child")).unwrap();
        // 公開が続けて失敗しても、保留は上限までで、新しいものが残る
        let mut last = String::new();
        for round in 0..(MAX_PENDING + 3) {
            pc.add(2000 + round as u64, "い", &format!("伊{round}"), "");
            assert_eq!(
                pc.sync(base.path(), 3000 + round as u64).error,
                Some(ErrorKind::PublishFailed)
            );
            last = format::digest(&device, &pc.record().unwrap().state);
        }
        let pending = pc.record().unwrap().published.unwrap().pending;
        assert_eq!(pending.len(), MAX_PENDING);
        assert_eq!(pending.last(), Some(&last));
    }

    #[test]
    fn confirming_a_publish_needs_the_record_to_still_expect_it() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        let device = pc.device();
        let published = Published {
            digest: "d".into(),
            pending: Vec::new(),
            history: Vec::new(),
            at: 5,
            local_revision: 1,
            revision: 1,
        };
        // フォルダーの変更で、公開した記録が空になっていた
        store::forget_folder(&pc.paths).unwrap();
        assert!(confirm_published(&pc.paths, &published, &device, None)
            .unwrap()
            .is_none());
        assert!(pc.record().unwrap().published.is_none());
        // 別の内容を公開する予定になっていても、済みにしない
        {
            let lock = store::lock(&pc.paths).unwrap();
            let mut record = lock.read_record().unwrap().unwrap();
            record.published = Some(Published {
                pending: vec!["x".into()],
                ..Published::default()
            });
            lock.write_record(&record).unwrap();
        }
        assert!(confirm_published(&pc.paths, &published, &device, None)
            .unwrap()
            .is_none());
        // この公開を待っていれば、済みにして、見つけた台数を返す
        let wait = |pc: &Pc| {
            let lock = store::lock(&pc.paths).unwrap();
            let mut record = lock.read_record().unwrap().unwrap();
            record.published = Some(Published {
                pending: vec!["d".into()],
                ..Published::default()
            });
            lock.write_record(&record).unwrap();
        };
        wait(&pc);
        let stat = folder::stat(&folder::sync_dir(base.path()), &format!("{device}.json"));
        let confirmation = confirm_published(&pc.paths, &published, &device, stat.as_ref())
            .unwrap()
            .unwrap();
        assert_eq!((confirmation.devices, confirmation.edited), (1, false));
        assert_eq!(pc.record().unwrap().published, Some(published.clone()));
        // 公開している間に編集されていれば、公開した分を済みにして、編集があったと返す
        wait(&pc);
        pc.add(2000, "い", "伊", "");
        let confirmation = confirm_published(&pc.paths, &published, &device, None)
            .unwrap()
            .unwrap();
        assert!(confirmation.edited);
        assert_eq!(pc.record().unwrap().published, Some(published));
        // 記録が無い・壊れているときも、何も書かない
        std::fs::write(pc.paths.sync_record(), "{broken").unwrap();
        assert!(
            confirm_published(&pc.paths, &Published::default(), &device, None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn an_unreadable_own_file_is_published_again() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        let own = own_file(&pc, base.path());
        std::fs::write(&own, "{not a device file").unwrap();
        let outcome = pc.sync(base.path(), 2000);
        assert!(outcome.error.is_none());
        assert!(
            outcome.published,
            "壊れた自分のファイルは、無いときと同じに公開し直す"
        );
        let file = format::parse_device_file(&std::fs::read(&own).unwrap()).unwrap();
        assert_eq!(file.state.live_count(), 1);
        assert_eq!(pc.record().unwrap().published.unwrap().pending.len(), 0);
    }

    #[test]
    fn unknown_header_items_of_the_own_file_survive_publishing() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        let own = own_file(&pc, base.path());
        // 新しい版の KuzuKey が見出しに足した項目（記録の行は同じ）
        let text = std::fs::read_to_string(&own).unwrap();
        let edited = text.replacen(r#""version":1,"#, r#""version":1,"future":{"x":1},"#, 1);
        assert_ne!(text, edited);
        std::fs::write(&own, edited).unwrap();
        let outcome = pc.sync(base.path(), 2000);
        assert!(outcome.error.is_none());
        assert_eq!(pc.device().len(), 32);
        // 編集して公開し直しても、残る
        pc.add(3000, "い", "伊", "");
        let outcome = pc.sync(base.path(), 3100);
        assert!(outcome.published && outcome.error.is_none());
        let file = format::parse_device_file(&std::fs::read(&own).unwrap()).unwrap();
        assert_eq!(file.state.live_count(), 2);
        assert_eq!(file.extra.get("future"), Some(&serde_json::json!({"x": 1})));
    }

    #[test]
    fn records_with_a_stamp_beyond_the_limits_are_not_taken_from_other_pcs() {
        let base = folder();
        let mut pc = Pc::new();
        pc.sync(base.path(), 1000);
        let directory = folder::sync_dir(base.path());
        let line = |word: &str, at: u64, seq: u64| {
            format!(
                r#"{{"reading":"う","word":"{word}","pos":"noun","comment":"","at":{at},"seq":{seq},"by":"{OTHER}"}}"#
            )
        };
        let lines = [
            line("遠い", format::MAX_STAMP_AT + 1, 0),
            line("多い", 5, u64::from(format::MAX_STAMP_SEQ) + 1),
            line("普通", 5, 0),
        ];
        let text = format!(
            r#"{{"format":"{}","version":1,"device":"{OTHER}","records":[{}]}}"#,
            format::DEVICE_FORMAT,
            lines.join(",")
        );
        std::fs::write(directory.join(format!("{OTHER}.json")), text).unwrap();
        let outcome = pc.sync(base.path(), 2000);
        assert!(outcome.error.is_none());
        // 時計を先へ進める行は取り込まず、時計も進まない
        assert_eq!(pc.words(), [entry("う", "普通", "")]);
        assert!(!outcome.future_stamp);
        assert!(pc.record().unwrap().clock.at < 100_000);
    }

    #[test]
    fn files_that_are_not_read_yet_make_the_run_stop() {
        let listed = |name: &str, len: u64| Listed {
            name: name.into(),
            len,
            modified: 7,
        };
        let seen = |len: u64| Seen {
            len,
            modified: 7,
            device: Some(OTHER.into()),
            newer: false,
        };
        let listing = [listed("a.json", 1), listed("b.json", 2)];
        let loaded = [Loaded {
            listed: listed("a.json", 1),
            result: Load::Retry,
        }];
        let mut recorded = BTreeMap::new();
        // b は読んでおらず、記録にも無い（記録が、読んだ後に作り直された）
        assert!(has_unread(&listing, &loaded, &recorded));
        // 大きさが違えば、見たことにならない
        recorded.insert("b.json".to_string(), seen(3));
        assert!(has_unread(&listing, &loaded, &recorded));
        recorded.insert("b.json".to_string(), seen(2));
        assert!(!has_unread(&listing, &loaded, &recorded));
        // 読んだものは、記録に無くてもよい
        assert!(!has_unread(&listing[..1], &loaded, &BTreeMap::new()));
        let mut memory = Memory {
            listing: Some(Vec::new()),
            ..Memory::default()
        };
        let outcome = retry_later(&mut memory);
        assert!(outcome.busy);
        assert!(memory.listing.is_none());
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_cannot_be_read_on_the_first_join_is_read_in_a_later_run() {
        use std::os::windows::fs::OpenOptionsExt;
        let base = folder();
        let mut other = Pc::new();
        other.add(500, "か", "蚊", "");
        other.sync(base.path(), 600);
        let other_file = own_file(&other, base.path());
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        // 他の PC のファイルを、別のプログラムが開いている
        let exclusive = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&other_file)
            .unwrap();
        let outcome = pc.sync(base.path(), 1100);
        assert!(outcome.error.is_none());
        assert!(outcome.published, "初回合流は、読めたものだけで進める");
        assert_eq!(pc.words(), [entry("あ", "亜", "")]);
        assert!(!pc
            .record()
            .unwrap()
            .seen
            .contains_key(&format!("{}.json", other.device())));
        drop(exclusive);
        // 前の回で読めなかったので、変わっていなくても読み直す
        let outcome = pc.sync(base.path(), 1200);
        assert!(outcome.dictionary_changed && !outcome.unchanged);
        assert_eq!(pc.words().len(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn an_unreadable_file_does_not_cause_a_publish_on_every_run() {
        use std::os::windows::fs::OpenOptionsExt;

        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        let directory = folder::sync_dir(base.path());
        std::fs::create_dir_all(&directory).unwrap();
        let other = directory.join(format!("{OTHER}.json"));
        std::fs::write(&other, "{}").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&other)
            .unwrap();
        assert!(pc.sync(base.path(), 1100).published);
        assert!(!pc.sync(base.path(), 1200).published);
        // 1 日たった回の公開し直しも、1 回だけ
        assert!(pc.sync(base.path(), 1100 + DAY_MS).published);
        assert!(!pc.sync(base.path(), 1200 + DAY_MS).published);
        drop(held);
    }

    #[test]
    fn after_a_day_everything_is_read_and_published_again() {
        let base = folder();
        let mut pc = Pc::new();
        pc.add(1000, "あ", "亜", "");
        pc.sync(base.path(), 1100);
        let own = own_file(&pc, base.path());
        let before = std::fs::read_to_string(&own).unwrap();
        // 何も変わらない間は、公開し直さない
        assert!(pc.sync(base.path(), 1100 + DAY_MS - 1).unchanged);
        assert_eq!(std::fs::read_to_string(&own).unwrap(), before);
        // 1 日たつと、内容が同じでも全部を読み直して、公開し直す
        let later = 1100 + DAY_MS;
        let outcome = pc.sync(base.path(), later);
        assert!(outcome.published && !outcome.unchanged);
        let after = std::fs::read_to_string(&own).unwrap();
        assert_ne!(after, before);
        assert!(after.contains(&format!(r#""written_at":{later}"#)));
        assert!(pc.record().unwrap().published.unwrap().pending.is_empty());
    }

    #[test]
    fn tombstones_beyond_the_limit_are_pruned_oldest_first() {
        use crate::model::{Entry, Key, Record, Stamp};
        const LETTERS: [char; 10] = ['あ', 'い', 'う', 'え', 'お', 'か', 'き', 'く', 'け', 'こ'];
        let base = folder();
        let mut pc = Pc::new();
        pc.sync(base.path(), 1000);
        let total = MAX_TOMBSTONES + 5;
        let records = (0..total).map(|n| {
            let reading: String = format!("{n:07}")
                .chars()
                .map(|digit| LETTERS[digit.to_digit(10).unwrap_or(0) as usize])
                .collect();
            Record {
                key: Key {
                    reading,
                    word: format!("語{n}"),
                    pos: "noun".into(),
                },
                entry: Entry {
                    comment: String::new(),
                    deleted: true,
                    stamp: Stamp {
                        at: 10 + n as u64,
                        seq: 0,
                        by: OTHER.into(),
                    },
                },
            }
        });
        let state = State::from_records(records);
        let bytes = write_device_file(OTHER, "PC", "1", 1, &state, &BTreeMap::new());
        let directory = folder::sync_dir(base.path());
        std::fs::write(directory.join(format!("{OTHER}.json")), bytes).unwrap();
        let outcome = pc.sync(base.path(), 2000);
        assert!(outcome.error.is_none());
        let record = pc.record().unwrap();
        assert_eq!(record.state.len(), MAX_TOMBSTONES);
        // 古いものから落ちる
        let key = |n: usize| Key {
            reading: format!("{n:07}")
                .chars()
                .map(|digit| LETTERS[digit.to_digit(10).unwrap_or(0) as usize])
                .collect(),
            word: format!("語{n}"),
            pos: "noun".into(),
        };
        assert!(record.state.get(&key(0)).is_none());
        assert!(record.state.get(&key(4)).is_none());
        assert!(record.state.get(&key(5)).is_some());
        assert!(record.state.get(&key(total - 1)).is_some());
    }

    #[test]
    fn future_stamps_are_kept_and_reported() {
        let base = folder();
        let mut pc = Pc::new();
        let directory = folder::sync_dir(base.path());
        std::fs::create_dir_all(&directory).unwrap();
        let mut state = State::new();
        let mut clock = Clock::default();
        let future = 1000 + DAY_MS * 3;
        state.add_words(&mut clock, OTHER, future, &[word("う", "宇", "未来")]);
        let bytes = write_device_file(OTHER, "PC", "1", 1, &state, &BTreeMap::new());
        std::fs::write(directory.join(format!("{OTHER}.json")), bytes).unwrap();
        let outcome = pc.sync(base.path(), 1000);
        assert!(outcome.future_stamp);
        assert_eq!(pc.words(), [entry("う", "宇", "未来")]);
        // 未来の記録を取り込んだ後の編集は、それより新しい刻印になり、消せる
        pc.remove(2000, "う", "宇");
        let record = pc.record().unwrap();
        assert!(record.state.max_stamp().unwrap().at >= future);
        assert!(pc.words().is_empty());
    }
}
