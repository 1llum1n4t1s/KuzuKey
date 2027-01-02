use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use google_drive::drive::Drive;
use google_drive::http::WinHttp;
use google_drive::sync::Cycle;
use google_drive::{auth, token};
use user_dictionary_sync::folder;
use user_dictionary_sync::run::{self, Context, Memory, Outcome};
use user_dictionary_sync::status::{self, ErrorKind, Status};
use user_dictionary_sync::store::{self, Paths, StoreError};

use crate::settings::{dictionary_sync_settings, DictionarySyncSettings};

const START_DELAY: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_secs(60);
const FOLDER_FAILURE_DELAY: Duration = Duration::from_secs(5 * 60);
const BUSY_DELAY: Duration = Duration::from_secs(5);
const BUSY_RETRIES: u32 = 3;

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

pub fn spawn(
    settings_file: Option<PathBuf>,
    refresh: impl Fn(bool) + Send + 'static,
) -> Arc<Waker> {
    let waker = Arc::new(Waker::default());
    let thread_waker = Arc::clone(&waker);
    let spawned = std::thread::Builder::new()
        .name("dictionary-sync".to_string())
        .spawn(move || worker(settings_file.as_deref(), &refresh, &thread_waker));
    if let Err(error) = spawned {
        shared::log_error!("Failed to start the dictionary sync thread: {error}");
    }
    waker
}

fn worker(settings_file: Option<&Path>, refresh: &dyn Fn(bool), waker: &Waker) {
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
    let mut logged = Vec::new();
    let mut destination = Destination::default();
    if let Some(settings) = dictionary_sync_settings(settings_file) {
        destination.observe(&settings);
    }
    let mut drive: Option<Drive> = None;
    loop {
        waker.wait(delay);
        delay = POLL;
        let Some(settings) = dictionary_sync_settings(settings_file) else {
            reload_guarded(refresh, false);
            retry_soon(&mut busy_runs, &mut delay);
            continue;
        };
        if destination.observe(&settings) {
            drive = None;
            memory.reset();
            last_success = 0;
            logged.clear();
        }
        let connection = settings.drive_connection.as_str();
        if !settings.enable || (settings.folder.is_empty() && connection.is_empty()) {
            if active {
                memory.reset();
                active = false;
            }
            busy_runs = 0;
            reload_guarded(refresh, false);
            continue;
        }
        active = true;
        let started = store::now_millis();
        let outcome = match destination.forget_old(|| store::forget_folder(&paths)) {
            Err(error) => Outcome {
                error: Some(match error {
                    StoreError::LockTimeout => ErrorKind::LockTimeout,
                    StoreError::DictionaryUnreadable => ErrorKind::DictionaryUnreadable,
                    StoreError::RecordNewer => ErrorKind::RecordNewer,
                    _ => ErrorKind::Other,
                }),
                ..Outcome::default()
            },
            Ok(()) if connection.is_empty() => {
                run_guarded(&settings, &paths, &forbidden, &computer, &mut memory)
            }
            Ok(()) => {
                let connected = || {
                    dictionary_sync_settings(settings_file).is_some_and(|current| {
                        current.enable && current.drive_connection == connection
                    })
                };
                let cycle = Cycle {
                    paths: &paths,
                    connection,
                    connected: &connected,
                    now: store::now_millis(),
                    computer: &computer,
                    app_version: env!("CARGO_PKG_VERSION"),
                };
                run_drive_guarded(&cycle, &mut drive, &mut memory)
            }
        };
        reload_guarded(refresh, outcome.dictionary_changed);
        if outcome.busy {
            retry_soon(&mut busy_runs, &mut delay);
            continue;
        }
        busy_runs = 0;
        let succeeded = outcome.error.is_none();
        if succeeded {
            last_success = started;
        }
        if let Some(error) = first_failure(&mut logged, outcome.error) {
            shared::log_error!("User dictionary sync failed: {error:?}");
        }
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
                    | ErrorKind::SignInRequired
                    | ErrorKind::DriveUnavailable
                    | ErrorKind::StorageFull
                    | ErrorKind::TooLarge
            )
        ) {
            delay = FOLDER_FAILURE_DELAY;
        }
    }
}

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
    guarded(memory, |memory| run::run_once(&context, memory))
}

fn run_drive_guarded(cycle: &Cycle<'_>, drive: &mut Option<Drive>, memory: &mut Memory) -> Outcome {
    if drive.is_none() {
        *drive = auth::client_secret()
            .zip(token::load(cycle.paths))
            .map(|(secret, token)| Drive::new(Arc::new(WinHttp), secret, &token));
    }
    let Some(client) = drive else {
        return Outcome {
            error: Some(ErrorKind::SignInRequired),
            ..Outcome::default()
        };
    };
    let outcome = guarded(memory, |memory| cycle.run(client, memory));
    if outcome.error == Some(ErrorKind::SignInRequired) {
        *drive = None;
    }
    outcome
}

fn first_failure(logged: &mut Vec<ErrorKind>, error: Option<ErrorKind>) -> Option<ErrorKind> {
    let Some(error) = error else {
        logged.clear();
        return None;
    };
    if logged.contains(&error) {
        return None;
    }
    logged.push(error);
    Some(error)
}

fn retry_soon(busy_runs: &mut u32, delay: &mut Duration) {
    *busy_runs = busy_runs.saturating_add(1);
    if *busy_runs <= BUSY_RETRIES {
        *delay = BUSY_DELAY;
    }
}

fn guarded(memory: &mut Memory, run: impl FnOnce(&mut Memory) -> Outcome) -> Outcome {
    catch_unwind(AssertUnwindSafe(|| run(memory))).unwrap_or_else(|_| {
        memory.reset();
        Outcome {
            error: Some(ErrorKind::Other),
            dictionary_changed: true,
            ..Outcome::default()
        }
    })
}

fn reload_guarded(refresh: &dyn Fn(bool), dictionary_changed: bool) {
    if catch_unwind(AssertUnwindSafe(|| refresh(dictionary_changed))).is_err() {
        shared::log_error!("Reloading the settings or the user dictionary panicked");
    }
}

#[derive(Default)]
struct Destination {
    current: Option<(String, String)>,
    forget: bool,
}

impl Destination {
    fn observe(&mut self, settings: &DictionarySyncSettings) -> bool {
        let next = (settings.folder.clone(), settings.drive_connection.clone());
        let changed = self
            .current
            .as_ref()
            .is_some_and(|current| *current != next);
        self.forget |= changed;
        self.current = Some(next);
        changed
    }

    fn forget_old<E>(&mut self, forget: impl FnOnce() -> Result<(), E>) -> Result<(), E> {
        if self.forget {
            forget()?;
            self.forget = false;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_logged_once_until_the_sync_succeeds() {
        use ErrorKind::{DriveUnavailable, LockTimeout};
        let mut logged = Vec::new();
        let steps = [
            (Some(DriveUnavailable), true),
            (Some(DriveUnavailable), false),
            (Some(LockTimeout), true),
            (Some(DriveUnavailable), false),
            (None, false),
            (Some(DriveUnavailable), true),
        ];
        for (error, written) in steps {
            assert_eq!(
                first_failure(&mut logged, error).is_some(),
                written,
                "{error:?}"
            );
        }
    }

    #[test]
    fn a_panicked_run_asks_for_a_reload() {
        let outcome = guarded(&mut Memory::default(), |_| panic!("sync panic for test"));
        assert_eq!(outcome.error, Some(ErrorKind::Other));
        assert!(outcome.dictionary_changed);
    }

    #[test]
    fn a_panicked_reload_does_not_stop_the_thread() {
        reload_guarded(&|_| panic!("reload panic for test"), true);
    }

    #[test]
    fn the_old_folder_is_forgotten_after_the_destination_changes() {
        let settings = |folder: &str, connection: &str| DictionarySyncSettings {
            enable: true,
            folder: folder.to_string(),
            drive_connection: connection.to_string(),
        };
        let forget = |destination: &mut Destination, ok: bool| {
            let mut called = false;
            let result = destination.forget_old(|| {
                called = true;
                if ok {
                    Ok(())
                } else {
                    Err(())
                }
            });
            (called, result.is_ok())
        };
        let mut destination = Destination::default();
        assert!(!destination.observe(&settings("a", "")));
        assert_eq!(forget(&mut destination, true), (false, true));
        assert!(destination.observe(&settings("b", "")));
        assert_eq!(forget(&mut destination, false), (true, false));
        assert!(!destination.observe(&settings("b", "")));
        assert_eq!(forget(&mut destination, true), (true, true));
        assert_eq!(forget(&mut destination, true), (false, true));
        assert!(destination.observe(&settings("b", "drive")));
        assert_eq!(forget(&mut destination, true), (true, true));
    }
}
