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

    unsafe {
        let exnewstyle = WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOPMOST.0;
        SetWindowLongW(HWND(hwnd), GWL_EXSTYLE, exnewstyle as i32);

        let style = WS_POPUP.0;
        SetWindowLongW(HWND(hwnd), GWL_STYLE, style as i32);
    };

    Ok(window)
}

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

pub fn get_candidate_window_position(
    caret: &RECT,
    size: PhysicalSize<i32>,
    reserved: PhysicalSize<i32>,
    above: Option<bool>,
) -> (f64, f64) {
    position_in(&work_area(caret), caret, size, reserved, above)
}

pub fn opens_above(work: &RECT, caret: &RECT, height: i32) -> bool {
    let above = caret.top - work.top;
    let below = work.bottom - caret.bottom;
    height <= above || (height > below && above >= below)
}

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

    let y = match above {
        Some(true) => caret.top - size.height,
        Some(false) => caret.bottom.min(work.bottom - size.height),
        None if caret.bottom + reserved.height > work.bottom => caret.top - size.height,
        None => caret.bottom,
    };
    let y = y.max(work.top);

    x = if x + reserved.width > work.right {
        work.right - reserved.width
    } else {
        x
    };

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

        assert_eq!(at(rect(100, 80, 101, 100)), (85.0, 100.0));
        assert_eq!(at(rect(900, 700, 901, 720)), (700.0, 500.0));
        assert_eq!(at(rect(5, 80, 6, 100)), (0.0, 100.0));
        let tall = PhysicalSize::new(300, 700);
        assert_eq!(
            position_in(&work, &rect(100, 400, 101, 420), tall, tall, None),
            (85.0, 0.0)
        );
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
        let work = rect(60, 0, 1000, 800);
        let at = |caret| indicator_position_in(&work, &caret, 90);

        assert_eq!(at(rect(500, 80, 501, 100)), (455.0, 100.0));
        assert_eq!(at(rect(70, 80, 71, 100)), (60.0, 100.0));
        assert_eq!(at(rect(990, 80, 991, 100)), (910.0, 100.0));
        assert_eq!(at(rect(500, 770, 501, 790)), (455.0, 680.0));
    }
}
