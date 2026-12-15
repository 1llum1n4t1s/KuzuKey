use std::sync::{LazyLock, Mutex, MutexGuard, TryLockError};

use super::{input_mode::InputMode, ipc_service::IPCService};

#[derive(Debug)]
pub struct IMEState {
    pub ipc_service: Option<IPCService>,
    pub input_mode: InputMode,
    /// このプロセスの最初の入力モードを設定どおりにした
    pub initial_mode_applied: bool,
}

pub static IME_STATE: LazyLock<Mutex<IMEState>> = LazyLock::new(|| {
    tracing::debug!("Creating IMEState");
    Mutex::new(IMEState {
        ipc_service: None,
        input_mode: InputMode::default(),
        initial_mode_applied: false,
    })
});

impl IMEState {
    pub fn get() -> anyhow::Result<MutexGuard<'static, IMEState>> {
        match IME_STATE.try_lock() {
            Ok(guard) => Ok(guard),
            // どこかで panic しても、中身を使って続ける（このアプリの入力が止まらないように）
            Err(TryLockError::Poisoned(poisoned)) => {
                IME_STATE.clear_poison();
                Ok(poisoned.into_inner())
            }
            Err(e) => anyhow::bail!("Failed to lock state: {:?}", e),
        }
    }
}
