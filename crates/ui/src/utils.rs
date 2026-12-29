use anyhow::{Context as _, Result};
use tao::{
    dpi::{LogicalSize, PhysicalSize},
    event_loop::EventLoop,
    platform::windows::{WindowBuilderExtWindows, WindowExtWindows},
    window::{Window, WindowBuilder},
};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST},
    UI::WindowsAndMessaging::{
        SetWindowLongW, GWL_EXSTYLE, GWL_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        WS_POPUP,
    },
};

use crate::UserEvent;

/// 枠も影も無く、フォーカスを奪わない最前面の窓（非表示で作る）。`size` を渡すと、スタイルの設定の前にその大きさにする。
pub fn popup_window(
    event_loop: &EventLoop<UserEvent>,
    title: &str,
    size: Option<LogicalSize<f64>>,
) -> Result<Window> {
    let window = WindowBuilder::new()
        .with_decorations(false)
        .with_title(title)
        .with_focused(false)
        .with_visible(false)
        .with_undecorated_shadow(false)
        .with_transparent(true)
        .build(event_loop)
        .context("Failed to create window")?;

    if let Some(size) = size {
        window.set_inner_size(size);
    }

    let hwnd = window.hwnd() as *mut std::ffi::c_void;

    // set extended window style
    // https://docs.microsoft.com/en-us/windows/win32/winmsg/extended-window-styles
    // https://docs.microsoft.com/en-us/windows/win32/winmsg/window-styles
    unsafe {
        let exnewstyle = WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOPMOST.0;
        SetWindowLongW(HWND(hwnd), GWL_EXSTYLE, exnewstyle as i32);

        let style = WS_POPUP.0;
        SetWindowLongW(HWND(hwnd), GWL_STYLE, style as i32);
    };

    Ok(window)
}

/// `rect` に一番近いモニターの作業領域（物理 px）。
pub fn work_area(rect: &RECT) -> RECT {
    let monitor = unsafe { MonitorFromRect(rect as *const _, MONITOR_DEFAULTTONEAREST) };

    let mut monitor_info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };

    unsafe {
        let _ = GetMonitorInfoW(monitor, &mut monitor_info);
    }

    monitor_info.rcWork
}

/// 入力位置 `caret` に出す、大きさ `size` の候補ウィンドウの左上（物理 px）。
/// 大きさは、これから適用する値を渡す（窓の今の大きさは、反映前のことがある）。
/// `reserved` は、語釈の面が出たときの大きさ。面が出入りしても一覧を動かさないよう、左端と上下の側はこれで決める。
/// `above` は、上に出すと決めた側（`opens_above`）。`None` なら下に出し、入りきらないときだけ上にする。
pub fn get_candidate_window_position(
    caret: &RECT,
    size: PhysicalSize<i32>,
    reserved: PhysicalSize<i32>,
    above: Option<bool>,
) -> (f64, f64) {
    position_in(&work_area(caret), caret, size, reserved, above)
}

/// 上に出したい一覧を、`caret` の上に出すか。`height` は、増える分も見込んだ高さ（物理 px）。
/// 上に入れば上、入らなければ下、どちらにも入らなければ広いほう。
pub fn opens_above(work: &RECT, caret: &RECT, height: i32) -> bool {
    let above = caret.top - work.top;
    let below = work.bottom - caret.bottom;
    height <= above || (height > below && above >= below)
}

/// 入力位置の中央の下に出す、一辺 `size` の入力モード表示の左上（物理 px）。
/// 作業領域からはみ出すときは、入力位置の上や内側へ寄せる。
pub fn indicator_position(caret: &RECT, size: i32) -> (f64, f64) {
    indicator_position_in(&work_area(caret), caret, size)
}

fn indicator_position_in(work: &RECT, caret: &RECT, size: i32) -> (f64, f64) {
    let x = (caret.left - size / 2)
        .min(work.right - size)
        .max(work.left);
    let y = if caret.bottom + size > work.bottom {
        caret.top - size
    } else {
        caret.bottom
    };
    let y = y.min(work.bottom - size).max(work.top);

    (x as f64, y as f64)
}

fn position_in(
    work: &RECT,
    caret: &RECT,
    size: PhysicalSize<i32>,
    reserved: PhysicalSize<i32>,
    above: Option<bool>,
) -> (f64, f64) {
    let mut x = caret.left - 15;

    // 側が決まっていなければ下に出し、下がはみ出すときは上に出す。決まっていればその側に出し、
    // はみ出す分は作業領域の内側へ寄せる
    let y = match above {
        Some(true) => caret.top - size.height,
        Some(false) => caret.bottom.min(work.bottom - size.height),
        None if caret.bottom + reserved.height > work.bottom => caret.top - size.height,
        None => caret.bottom,
    };
    // 上にも入りきらないときは、上端に寄せる
    let y = y.max(work.top);

    // If the right of the candidate window is hidden, show it to the left
    x = if x + reserved.width > work.right {
        work.right - reserved.width
    } else {
        x
    };

    // If the left of the candidate window is hidden, show it to the right
    x = if x < work.left { work.left } else { x };

    (x as f64, y as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_stays_inside_the_work_area() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        let work = rect(0, 0, 1000, 800);
        let size = PhysicalSize::new(300, 200);
        let at = |caret| position_in(&work, &caret, size, size, None);

        // 入力位置の下に、少し左へずらして出す
        assert_eq!(at(rect(100, 80, 101, 100)), (85.0, 100.0));
        // 下にはみ出すときは上、右にはみ出すときは右端に寄せる
        assert_eq!(at(rect(900, 700, 901, 720)), (700.0, 500.0));
        // 左にはみ出すときは左端に寄せる
        assert_eq!(at(rect(5, 80, 6, 100)), (0.0, 100.0));
        // 上にも下にも入りきらないときは上端に寄せる
        let tall = PhysicalSize::new(300, 700);
        assert_eq!(
            position_in(&work, &rect(100, 400, 101, 420), tall, tall, None),
            (85.0, 0.0)
        );
        // 語釈の面が出入りしても、左端と上下の側は変わらない
        let wide = PhysicalSize::new(600, 250);
        let caret = rect(700, 560, 701, 580);
        assert_eq!(position_in(&work, &caret, size, wide, None), (400.0, 360.0));
        assert_eq!(position_in(&work, &caret, wide, wide, None), (400.0, 310.0));
    }

    #[test]
    fn indicator_stays_inside_the_work_area() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        // 左端に縦向きのタスクバーがある
        let work = rect(60, 0, 1000, 800);
        let at = |caret| indicator_position_in(&work, &caret, 90);

        assert_eq!(at(rect(500, 80, 501, 100)), (455.0, 100.0));
        assert_eq!(at(rect(70, 80, 71, 100)), (60.0, 100.0));
        assert_eq!(at(rect(990, 80, 991, 100)), (910.0, 100.0));
        // 下にはみ出すときは入力位置の上
        assert_eq!(at(rect(500, 770, 501, 790)), (455.0, 680.0));
    }
}
