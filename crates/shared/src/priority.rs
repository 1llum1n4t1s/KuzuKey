//! 文字入力に応えるプロセス（server・ui）の優先度。

use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, ProcessPowerThrottling, SetPriorityClass, SetProcessInformation,
    HIGH_PRIORITY_CLASS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
};

/// 自分の優先度を「高」にし、省電力のために遅くされないようにする。ほかのアプリが CPU を使い切っていても
/// 入力に応えるため（Windows 標準の入力部品 ctfmon・TextInputHost も「高」で動く）。
/// 「高」は子プロセスに引き継がれない。失敗しても、元の優先度のまま動く。
pub fn raise_for_input() {
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: 自分のプロセスの擬似ハンドルで、state は呼び出しの間生きていて、大きさも合っている。
    unsafe {
        if SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS) == 0 {
            crate::log_error!(
                "Failed to raise the priority: {}",
                std::io::Error::last_os_error()
            );
        }
        // Windows 10 の古い版には無いので、失敗は無視する
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const state).cast(),
            std::mem::size_of_val(&state) as u32,
        );
    }
}
