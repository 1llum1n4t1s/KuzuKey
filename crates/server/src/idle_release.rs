//! 裏で読み込み、使わない間は手放す、大きいもの。

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

enum State<T> {
    Released,
    Loading,
    Loaded(Arc<T>),
    /// 読めなかった。読み直さない
    Failed,
}

struct Shared<T> {
    state: Mutex<(State<T>, Instant)>,
    finished: Condvar,
    idle: Duration,
    load: Box<dyn Fn() -> Option<T> + Send + Sync>,
}

pub struct IdleRelease<T>(Arc<Shared<T>>);

impl<T: Send + Sync + 'static> IdleRelease<T> {
    /// `idle` の間 `get` が呼ばれなければ手放す。
    pub fn new(idle: Duration, load: impl Fn() -> Option<T> + Send + Sync + 'static) -> Self {
        Self(Arc::new(Shared {
            state: Mutex::new((State::Released, Instant::now())),
            finished: Condvar::new(),
            idle,
            load: Box::new(load),
        }))
    }

    /// 読み終わっていれば返す。手放していれば、裏で読み込み始めて `None` を返す。
    pub fn get(&self) -> Option<Arc<T>> {
        let mut guard = self.0.lock();
        guard.1 = Instant::now();
        match &guard.0 {
            State::Loaded(value) => Some(Arc::clone(value)),
            State::Loading | State::Failed => None,
            State::Released => {
                let shared = Arc::clone(&self.0);
                let spawned = std::thread::Builder::new().spawn(move || shared.keep());
                if spawned.is_ok() {
                    guard.0 = State::Loading;
                }
                None
            }
        }
    }

    /// 読めなかった。
    pub fn failed(&self) -> bool {
        matches!(self.0.lock().0, State::Failed)
    }

    /// 読み込みを待つ。
    pub fn wait(&self) {
        self.get();
        let guard = self.0.lock();
        drop(
            self.0
                .finished
                .wait_while(guard, |(state, _)| matches!(state, State::Loading))
                .unwrap_or_else(PoisonError::into_inner),
        );
    }
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, (State<T>, Instant)> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn keep(&self) {
        let loaded = catch_unwind(AssertUnwindSafe(|| (self.load)())).unwrap_or_default();
        let failed = loaded.is_none();
        self.lock().0 = loaded.map_or(State::Failed, |value| State::Loaded(Arc::new(value)));
        self.finished.notify_all();
        if failed {
            return;
        }
        loop {
            let mut guard = self.lock();
            let left = self.idle.saturating_sub(guard.1.elapsed());
            if left.is_zero() {
                let released = std::mem::replace(&mut guard.0, State::Released);
                // 手放すのに時間がかかるので、その間 `get` を待たせない
                drop(guard);
                drop(released);
                return;
            }
            drop(guard);
            std::thread::sleep(left);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn counted(idle: Duration, value: Option<u8>) -> (IdleRelease<u8>, Arc<AtomicUsize>) {
        let loads = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&loads);
        let kept = IdleRelease::new(idle, move || {
            counter.fetch_add(1, Ordering::SeqCst);
            value
        });
        (kept, loads)
    }

    #[test]
    fn loads_once_while_it_is_used() {
        let (kept, loads) = counted(Duration::from_secs(600), Some(7));
        kept.wait();
        assert_eq!(kept.get().as_deref(), Some(&7));
        assert_eq!(kept.get().as_deref(), Some(&7));
        assert_eq!(loads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn releases_when_idle_and_loads_again() {
        let (kept, loads) = counted(Duration::from_millis(20), Some(7));
        kept.wait();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !matches!(kept.0.lock().0, State::Released) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        kept.wait();
        assert_eq!(loads.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn does_not_load_again_after_a_failure() {
        let (kept, loads) = counted(Duration::from_secs(600), None);
        kept.wait();
        kept.wait();
        assert_eq!(kept.get(), None);
        assert!(kept.failed());
        assert_eq!(loads.load(Ordering::SeqCst), 1);
    }
}
