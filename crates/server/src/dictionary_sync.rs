//! ユーザー辞書の同期の専用スレッド。同期フォルダーを読み書きし、他の PC の変更を取り込むのは server だけ。
//!
//! 変換用のロックの外で動き、辞書が変わったときだけ、呼び出し側（`reload`）に変換エンジンの辞書を読み直させる。
//! 起動の 10 秒後に 1 回、以後は 60 秒ごと（フォルダーの失敗の後は 5 分あけて）と、UpdateConfig で起こされたときに
//! 1 回行う。ファイルの監視はしない。1 回の流れは `user_dictionary_sync::run`。

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use user_dictionary_sync::folder;
use user_dictionary_sync::run::{self, Context, Memory, Outcome};
use user_dictionary_sync::status::{self, ErrorKind, Status};
use user_dictionary_sync::store::{self, Paths};

use crate::settings::{dictionary_sync_settings, DictionarySyncSettings};

const START_DELAY: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_secs(60);
const FOLDER_FAILURE_DELAY: Duration = Duration::from_secs(5 * 60);
const BUSY_DELAY: Duration = Duration::from_secs(5);
/// 続けて busy でもこの回数までは短い間隔でやり直す（それ以上は直らない原因とみなし、`POLL` に戻す）
const BUSY_RETRIES: u32 = 3;

/// スレッドを起こす合図。待っている間に鳴らされたら、次の待ちはすぐ終わる。
#[derive(Default)]
pub struct Waker {
    pending: Mutex<bool>,
    signal: Condvar,
}

impl Waker {
    pub fn wake(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            *pending = true;
            self.signal.notify_all();
        }
    }

    /// 起こされるか `timeout` が過ぎるまで待つ。
    pub(crate) fn wait(&self, timeout: Duration) {
        let Ok(mut pending) = self.pending.lock() else {
            std::thread::sleep(timeout);
            return;
        };
        if !*pending {
            if let Ok((guard, _)) = self.signal.wait_timeout_while(pending, timeout, |p| !*p) {
                pending = guard;
            } else {
                return;
            }
        }
        *pending = false;
    }
}

/// 同期のスレッドを始める。`reload` は、`user_dictionary.json` が変わったときに呼ぶ（変換エンジンの辞書の読み直し）。
pub fn spawn(settings_file: Option<PathBuf>, reload: impl Fn() + Send + 'static) -> Arc<Waker> {
    let waker = Arc::new(Waker::default());
    let thread_waker = Arc::clone(&waker);
    let spawned = std::thread::Builder::new()
        .name("dictionary-sync".to_string())
        .spawn(move || worker(settings_file.as_deref(), &reload, &thread_waker));
    if let Err(error) = spawned {
        shared::log_error!("Failed to start the dictionary sync thread: {error}");
    }
    waker
}

fn worker(settings_file: Option<&Path>, reload: &dyn Fn(), waker: &Waker) {
    let Some(paths) = Paths::from_env() else {
        return;
    };
    let forbidden: Vec<PathBuf> = [
        Some(paths.data_dir.clone()),
        Some(paths.local_dir.clone()),
        shared::install_dir(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let computer = std::env::var("COMPUTERNAME").unwrap_or_default();
    let mut memory = Memory::default();
    let mut last_success = status::read(&paths).map_or(0, |status| status.last_success_at);
    let mut active = false;
    let mut delay = START_DELAY;
    let mut busy_runs = 0_u32;
    loop {
        waker.wait(delay);
        delay = POLL;
        let settings = dictionary_sync_settings(settings_file);
        if !settings.enable || settings.folder.is_empty() {
            // 止めている間は、フォルダーに触らない。再開したときは、全部を読み直す
            if active {
                memory.reset();
                active = false;
            }
            continue;
        }
        active = true;
        // 設定アプリは、頼んだ後に始まった同期だけを待ち終わりとみなすので、始めた時刻を残す
        let started = store::now_millis();
        let outcome = run_guarded(&settings, &paths, &forbidden, &computer, &mut memory);
        if outcome.dictionary_changed {
            reload();
        }
        if outcome.busy {
            busy_runs = busy_runs.saturating_add(1);
            if busy_runs <= BUSY_RETRIES {
                delay = BUSY_DELAY;
            }
            continue;
        }
        busy_runs = 0;
        let succeeded = outcome.error.is_none();
        if succeeded {
            last_success = started;
        }
        report(&outcome);
        let written = status::write(
            &paths,
            &Status {
                checked_at: started,
                last_success_at: last_success,
                devices: outcome.devices,
                error: outcome.error,
                newer_version: outcome.newer_version,
                future_stamp: outcome.future_stamp,
            },
        );
        if let Err(error) = written {
            shared::log_error!("Failed to write the dictionary sync status: {error}");
        }
        if matches!(
            outcome.error,
            Some(
                ErrorKind::FolderMissing
                    | ErrorKind::FolderInvalid
                    | ErrorKind::FolderUnavailable
                    | ErrorKind::PublishFailed
            )
        ) {
            delay = FOLDER_FAILURE_DELAY;
        }
    }
}

/// 1 回の同期。途中で panic しても、スレッドを止めない。
fn run_guarded(
    settings: &DictionarySyncSettings,
    paths: &Paths,
    forbidden: &[PathBuf],
    computer: &str,
    memory: &mut Memory,
) -> Outcome {
    let base = Path::new(&settings.folder);
    if folder::check_location(base, forbidden).is_err() {
        return Outcome {
            error: Some(ErrorKind::FolderInvalid),
            ..Outcome::default()
        };
    }
    let context = Context {
        paths,
        base,
        now: store::now_millis(),
        computer,
        app_version: env!("CARGO_PKG_VERSION"),
    };
    catch_unwind(AssertUnwindSafe(|| run::run_once(&context, memory))).unwrap_or_else(|_| {
        memory.reset();
        Outcome {
            error: Some(ErrorKind::Other),
            ..Outcome::default()
        }
    })
}

/// 失敗だけを、種別でログに残す（語・コメント・パスは書かない）。
fn report(outcome: &Outcome) {
    if let Some(error) = outcome.error {
        shared::log_error!("User dictionary sync failed: {error:?}");
    }
}
