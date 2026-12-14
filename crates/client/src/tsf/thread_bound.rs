//! STA に縛られた状態を、COM オブジェクトの中に置くための入れ物。
//!
//! COM の実装は `Send + Sync` を求められるが、TSF の interface はどちらでもない。
//! 中身には作ったスレッドからだけ触れさせ、ほかのスレッドにはエラーを返す。

use std::{
    fmt,
    mem::ManuallyDrop,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};

use anyhow::{Context as _, Result};

static NEXT_KEY: AtomicU64 = AtomicU64::new(0);

thread_local! {
    // OS のスレッド ID はスレッドの終了後に再利用されるので、使い回されない通し番号を持つ
    static KEY: u64 = NEXT_KEY.fetch_add(1, Relaxed);
}

/// TLS の破棄中は `None`（どのスレッドの持ち物でもないと扱う）。
fn current_key() -> Option<u64> {
    KEY.try_with(|key| *key).ok()
}

pub struct ThreadBound<T> {
    owner: Option<u64>,
    value: ManuallyDrop<T>,
}

// SAFETY: `value` に触れる経路は `get` と `Drop` と `Debug` だけで、どれも owner のスレッドで
// あることを確かめてから触れる。ほかのスレッドで drop されたときは、中身に触れずに残す。
unsafe impl<T> Send for ThreadBound<T> {}
unsafe impl<T> Sync for ThreadBound<T> {}

impl<T> ThreadBound<T> {
    pub fn new(value: T) -> Self {
        Self {
            owner: current_key(),
            value: ManuallyDrop::new(value),
        }
    }

    fn is_owner(&self) -> bool {
        self.owner.is_some() && self.owner == current_key()
    }

    pub fn get(&self) -> Result<&T> {
        self.is_owner()
            .then(|| &*self.value)
            .context("accessed from a foreign thread")
    }
}

impl<T: Default> Default for ThreadBound<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: fmt::Debug> fmt::Debug for ThreadBound<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.get() {
            Ok(value) => value.fmt(f),
            Err(_) => f.write_str("<other thread>"),
        }
    }
}

impl<T> Drop for ThreadBound<T> {
    fn drop(&mut self) {
        if self.is_owner() {
            // SAFETY: drop は 1 回だけ呼ばれ、この後 `value` は使われない
            unsafe { ManuallyDrop::drop(&mut self.value) };
        } else {
            tracing::warn!(
                "Leaked a value released on a foreign thread: {}",
                std::any::type_name::<T>()
            );
        }
    }
}
