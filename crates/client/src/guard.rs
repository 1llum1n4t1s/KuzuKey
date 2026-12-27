//! panic を DLL の外へ出さないための包み。
//!
//! この DLL は全アプリに読み込まれるので、panic がホストアプリを巻き込まないよう、
//! COM の入口で受けて記録し、失敗として返す（`macros::anyhow` も同じ方針）。

use std::{
    any::Any,
    panic::{catch_unwind, AssertUnwindSafe},
};

use windows::{core::HRESULT, Win32::Foundation::E_FAIL};

fn message(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "unknown panic".to_string()
    }
}

/// `f` が panic したら記録して `None` を返す。
fn run<T>(f: impl FnOnce() -> T) -> Option<T> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(value) => Some(value),
        Err(payload) => {
            tracing::debug!("Panic: {}", message(payload.as_ref()));
            None
        }
    }
}

/// 失敗を返せない入口（窓プロシージャ）用。panic したら `fallback`。
pub fn value<T>(fallback: T, f: impl FnOnce() -> T) -> T {
    run(f).unwrap_or(fallback)
}

/// `windows::core::Result` を返す入口用。panic したら `E_FAIL`。
pub fn result<T>(f: impl FnOnce() -> windows::core::Result<T>) -> windows::core::Result<T> {
    run(f).unwrap_or_else(|| Err(E_FAIL.into()))
}

/// `HRESULT` を返す入口用。panic したら `E_FAIL`。
pub fn hresult(f: impl FnOnce() -> HRESULT) -> HRESULT {
    run(f).unwrap_or(E_FAIL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::S_OK;

    #[test]
    fn panics_become_failures() {
        assert_eq!(hresult(|| S_OK), S_OK);
        assert_eq!(hresult(|| panic!("boom")), E_FAIL);
        let failed: windows::core::Result<()> = result(|| panic!("{}", "boom"));
        assert_eq!(failed.map_err(|e| e.code()), Err(E_FAIL));
        assert_eq!(result(|| Ok(1)).ok(), Some(1));
    }
}
