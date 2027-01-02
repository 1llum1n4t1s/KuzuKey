use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rewrite::download::{FetchError, Progress};
use shared::proto::get_rewrite_status_response::{Error, State};
use shared::proto::GetRewriteStatusResponse;

use crate::dictionary_sync::Waker;

const POLL_SETTINGS: Duration = Duration::from_secs(60);
const NETWORK_RETRY: Duration = Duration::from_secs(5 * 60);

const STALLED_ROUNDS: u32 = 3;

#[derive(Default)]
struct Stall {
    longest: u64,
    rounds: u32,
}

impl Stall {
    fn retries(&mut self, received: Option<u64>) -> bool {
        match received {
            Some(length) if length > self.longest => {
                self.longest = length;
                self.rounds = 0;
            }
            Some(_) => self.rounds += 1,
            None => {}
        }
        self.rounds < STALLED_ROUNDS
    }
}

pub(crate) type Fetch<'a> =
    dyn Fn(&dyn Fn() -> bool, &dyn Fn(Progress)) -> Result<(), FetchError> + 'a;

#[derive(Clone, Copy)]
struct Phase {
    state: State,
    received: u64,
    error: Error,
}

pub(crate) struct ModelFetch {
    name: &'static str,
    total: u64,
    setting: Mutex<()>,
    enabled: AtomicBool,
    retry: AtomicBool,
    phase: Mutex<Phase>,
    waker: Waker,
}

impl ModelFetch {
    pub(crate) fn new(name: &'static str, total: u64, enabled: bool) -> Self {
        Self {
            name,
            total,
            setting: Mutex::new(()),
            enabled: AtomicBool::new(enabled),
            retry: AtomicBool::new(false),
            phase: Mutex::new(Phase {
                state: State::Off,
                received: 0,
                error: Error::None,
            }),
            waker: Waker::default(),
        }
    }

    fn phase(&self) -> MutexGuard<'_, Phase> {
        self.phase.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, state: State, received: u64, error: Error) {
        *self.phase() = Phase {
            state,
            received,
            error,
        };
    }

    pub(crate) fn setting(&self) -> MutexGuard<'_, ()> {
        self.setting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn apply_setting(&self, read: impl FnOnce() -> Option<bool>) -> Option<bool> {
        let _setting = self.setting();
        let enabled = read()?;
        let was = self.enabled.swap(enabled, Ordering::AcqRel);
        if enabled && !was {
            self.set(State::Verifying, 0, Error::None);
        }
        Some(enabled)
    }

    pub(crate) fn wake(&self) {
        self.waker.wake();
    }

    pub(crate) fn verify_again(&self) {
        self.set(State::Verifying, 0, Error::None);
        self.wake();
    }

    #[cfg(any(feature = "zenzai", test))]
    pub(crate) fn mark_broken(&self) {
        let mut phase = self.phase();
        if phase.state == State::Ready {
            phase.state = State::Failed;
            phase.error = Error::Load;
        }
    }

    pub(crate) fn ready(&self) -> bool {
        self.enabled.load(Ordering::Acquire) && self.phase().state == State::Ready
    }

    pub(crate) fn status(&self, supported: bool, retry: bool) -> GetRewriteStatusResponse {
        if retry {
            let mut phase = self.phase();
            if phase.state == State::Failed {
                phase.state = State::Verifying;
                phase.error = Error::None;
                self.retry.store(true, Ordering::Release);
                self.waker.wake();
            }
        }
        let mut phase = *self.phase();
        if !supported {
            phase.state = State::Unsupported;
        } else if !self.enabled.load(Ordering::Acquire) {
            phase.state = State::Off;
        }
        GetRewriteStatusResponse {
            state: phase.state.into(),
            received: phase.received,
            total: self.total,
            error: if phase.state == State::Failed {
                phase.error.into()
            } else {
                Error::None.into()
            },
        }
    }

    pub(crate) fn run(&self, apply: &dyn Fn(), fetch: &Fetch<'_>, finished: &dyn Fn() -> bool) {
        let mut delay = Duration::ZERO;
        let mut retry_at: Option<Instant> = None;
        let mut logged = None;
        let mut stall = Stall::default();
        loop {
            self.waker.wait(delay);
            delay = POLL_SETTINGS;
            apply();
            if !self.enabled.load(Ordering::Acquire) {
                self.set(State::Off, 0, Error::None);
                (retry_at, logged) = (None, None);
                continue;
            }
            let retry = self.retry.swap(false, Ordering::AcqRel);
            let failed = self.phase().state == State::Failed;
            if retry || !failed {
                (logged, stall) = (None, Stall::default());
            }
            if failed && !retry && retry_at.is_none_or(|at| Instant::now() < at) {
                continue;
            }
            retry_at = None;
            let longest = Cell::new(None);
            let result = fetch(
                &|| !self.enabled.load(Ordering::Acquire),
                &|progress| match progress {
                    Progress::Resuming(received) => {
                        self.set(State::Downloading, received, Error::None);
                    }
                    Progress::Downloading(received) => {
                        longest.set(longest.get().max(Some(received)));
                        self.set(State::Downloading, received, Error::None);
                    }
                    Progress::Verifying => self.set(State::Verifying, self.total, Error::None),
                },
            );
            let received = self.phase().received;
            match result {
                Ok(()) => {
                    logged = None;
                    if self.phase().state == State::Ready || finished() {
                        self.set(State::Ready, self.total, Error::None);
                    } else {
                        self.set(State::Failed, self.total, Error::Load);
                    }
                }
                Err(FetchError::Cancelled) => self.set(State::Off, 0, Error::None),
                Err(error) => {
                    if logged != Some(error) {
                        shared::log_error!("Failed to get the {} model: {error:?}", self.name);
                        logged = Some(error);
                    }
                    if error == FetchError::Network && stall.retries(longest.get()) {
                        retry_at = Some(Instant::now() + NETWORK_RETRY);
                    }
                    let error = match error {
                        FetchError::Network => Error::Network,
                        FetchError::DiskFull => Error::DiskFull,
                        FetchError::Corrupt => Error::Corrupt,
                        FetchError::Cancelled | FetchError::Storage => Error::Storage,
                    };
                    self.set(State::Failed, received, error);
                }
            }
        }
    }

    pub(crate) fn fail_without_a_place(&self) {
        self.set(State::Failed, 0, Error::Storage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::sync::Arc;

    #[test]
    fn announces_each_arrival_and_fetches_again_after_a_retry() {
        let model = Arc::new(ModelFetch::new("test", 10, false));
        let (arrived, arrivals) = mpsc::channel();
        let results = Mutex::new(vec![
            (true, Ok(())),
            (false, Ok(())),
            (false, Ok(())),
            (false, Err(FetchError::Corrupt)),
        ]);
        let loads = Arc::new(AtomicBool::new(true));
        let loaded = Arc::clone(&loads);
        let worker = Arc::clone(&model);
        std::thread::spawn(move || {
            worker.run(
                &|| {},
                &|_, progress| {
                    let (verified, result) =
                        results.lock().unwrap().pop().unwrap_or((true, Ok(())));
                    if verified {
                        progress(Progress::Verifying);
                    }
                    result
                },
                &|| {
                    arrived.send(()).unwrap();
                    loaded.load(Ordering::SeqCst)
                },
            );
        });
        let wait_for = |state: State| {
            let start = Instant::now();
            while model.status(true, false).state() != state {
                assert!(start.elapsed() < Duration::from_secs(20), "{state:?}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };

        model.apply_setting(|| Some(true));
        model.wake();
        wait_for(State::Failed);
        assert_eq!(model.status(true, false).error(), Error::Corrupt);
        assert!(arrivals.try_recv().is_err());

        model.status(true, true);
        wait_for(State::Ready);
        assert!(model.ready());
        assert!(arrivals.try_recv().is_ok());

        model.wake();
        std::thread::sleep(Duration::from_millis(100));
        assert!(arrivals.try_recv().is_err());
        model.wake();
        arrivals.recv_timeout(Duration::from_secs(20)).unwrap();
        wait_for(State::Ready);

        loads.store(false, Ordering::SeqCst);
        model.wake();
        arrivals.recv_timeout(Duration::from_secs(20)).unwrap();
        wait_for(State::Failed);
        assert_eq!(model.status(true, false).error(), Error::Load);
        loads.store(true, Ordering::SeqCst);
        model.status(true, true);
        arrivals.recv_timeout(Duration::from_secs(20)).unwrap();
        wait_for(State::Ready);

        model.mark_broken();
        wait_for(State::Failed);
        model.status(true, true);
        wait_for(State::Ready);
        assert!(arrivals.try_recv().is_ok());

        model.apply_setting(|| Some(false));
        assert!(!model.ready());
        assert_eq!(model.status(true, false).state(), State::Off);
    }
}
