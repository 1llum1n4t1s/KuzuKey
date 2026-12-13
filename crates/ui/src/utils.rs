use tao::dpi::PhysicalSize;
use windows::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST},
};

/// `rect` に一番近いモニターの作業領域（物理 px）。
pub fn work_area(rect: &RECT) -> RECT {
    let monitor = unsafe { MonitorFromRect(rect as *const _, MONITOR_DEFAULTTONEAREST) };

    let mut monitor_info = MONITORINFO::default();
    monitor_info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;

    unsafe {
        let _ = GetMonitorInfoW(monitor, &mut monitor_info);
    }

    monitor_info.rcWork
}

/// 入力位置 `caret` に出す、大きさ `size` の候補ウィンドウの左上（物理 px）。
/// 大きさは、これから適用する値を渡す（窓の今の大きさは、反映前のことがある）。
pub fn get_candidate_window_position(caret: &RECT, size: PhysicalSize<i32>) -> (f64, f64) {
    position_in(&work_area(caret), caret, size)
}

fn position_in(work: &RECT, caret: &RECT, size: PhysicalSize<i32>) -> (f64, f64) {
    let mut x = caret.left - 15;
    let mut y = caret.bottom;

    // If the bottom of the candidate window is hidden, show it above
    y = if y + size.height > work.bottom {
        caret.top - size.height
    } else {
        y
    };

    // If the right of the candidate window is hidden, show it to the left
    x = if x + size.width > work.right {
        work.right - size.width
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
        let at = |caret| position_in(&work, &caret, size);

        // 入力位置の下に、少し左へずらして出す
        assert_eq!(at(rect(100, 80, 101, 100)), (85.0, 100.0));
        // 下にはみ出すときは上、右にはみ出すときは右端に寄せる
        assert_eq!(at(rect(900, 700, 901, 720)), (700.0, 500.0));
        // 左にはみ出すときは左端に寄せる
        assert_eq!(at(rect(5, 80, 6, 100)), (0.0, 100.0));
    }
}
