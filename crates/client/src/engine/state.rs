use std::{
    sync::{LazyLock, Mutex, MutexGuard, TryLockError},
    time::{Duration, Instant},
};

use super::{input_mode::InputMode, ipc_service::IPCService, settings::ClientConfig};

/// 接続を試した時刻。続けて失敗する間、キーのたびには試さない。
#[derive(Debug)]
pub struct Retry {
    last: Option<Instant>,
}

impl Retry {
    pub const fn new() -> Self {
        Self { last: None }
    }

    /// 前の試行から `interval` が経っていれば、`now` を記録して true。
    pub fn begin(&mut self, now: Instant, interval: Duration) -> bool {
        if self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < interval)
        {
            return false;
        }
        self.last = Some(now);
        true
    }

    /// 次の `begin` を、間隔に関係なく試せるようにする。
    pub fn reset(&mut self) {
        self.last = None;
    }
}

#[derive(Debug)]
pub struct IMEState {
    pub ipc_service: Option<IPCService>,
    pub retry: Retry,
    pub input_mode: InputMode,
    /// このプロセスの最初の入力モードを設定どおりにした
    pub initial_mode_applied: bool,
}

pub static IME_STATE: LazyLock<Mutex<IMEState>> = LazyLock::new(|| {
    tracing::debug!("Creating IMEState");
    Mutex::new(IMEState {
        ipc_service: None,
        retry: Retry::new(),
        input_mode: InputMode::default(),
        initial_mode_applied: false,
    })
});

impl IMEState {
    pub fn get() -> anyhow::Result<MutexGuard<'static, IMEState>> {
        match IME_STATE.try_lock() {
            Ok(guard) => Ok(guard),
            Err(TryLockError::Poisoned(poisoned)) => {
                IME_STATE.clear_poison();
                Ok(poisoned.into_inner())
            }
            Err(e) => anyhow::bail!("Failed to lock state: {:?}", e),
        }
    }

    /// 最初の入力モードを当てる。アプリ（プロセス）で 1 回だけで、以後は利用者が切り替えたモードを保つ。
    /// server に尋ねられなかった設定では当てない（次に受け取れたときに当てる）。
    pub fn apply_initial_mode(&mut self, config: &ClientConfig) {
        if self.initial_mode_applied || !config.from_server {
            return;
        }
        self.initial_mode_applied = true;
        if config.start_in_kana {
            self.input_mode = InputMode::Kana;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::{proto::RewriteStyle, KeyConfig};

    #[test]
    fn the_initial_mode_waits_for_the_server_and_is_applied_once() {
        let mut config = ClientConfig {
            live_conversion: true,
            keys: KeyConfig::default(),
            context_at_start: false,
            rewrite: false,
            rewrite_button: false,
            translate_to: RewriteStyle::English,
            theme: String::new(),
            font_family: String::new(),
            bold: false,
            start_in_kana: true,
            from_server: false,
        };
        let mut state = IMEState {
            ipc_service: None,
            retry: Retry::new(),
            input_mode: InputMode::Latin,
            initial_mode_applied: false,
        };
        state.apply_initial_mode(&config);
        assert!(!state.initial_mode_applied && state.input_mode == InputMode::Latin);
        config.from_server = true;
        state.apply_initial_mode(&config);
        assert!(state.initial_mode_applied && state.input_mode == InputMode::Kana);
        state.input_mode = InputMode::Latin;
        state.apply_initial_mode(&config);
        assert!(state.input_mode == InputMode::Latin);
    }

    #[test]
    fn retries_only_after_the_interval_or_a_reset() {
        let interval = Duration::from_secs(2);
        let start = Instant::now();
        let mut retry = Retry::new();
        assert!(retry.begin(start, interval));
        assert!(!retry.begin(start + Duration::from_millis(1999), interval));
        assert!(retry.begin(start + interval, interval));
        assert!(!retry.begin(start, interval));
        retry.reset();
        assert!(retry.begin(start + interval, interval));
    }
}
