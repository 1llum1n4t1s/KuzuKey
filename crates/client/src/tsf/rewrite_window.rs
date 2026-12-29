//! 言い換えの通知と、ボタンや対象の見張りのタイマーを受ける、TSF のスレッドのメッセージ専用の窓。
//!
//! 受信するタスクは `notifier` で `PostMessage` するだけで、取り込むのはこの窓のスレッド。
//! ui.exe は、クリックで選ばれた候補を、この窓へ `PostMessage` する。

use std::sync::OnceLock;

use anyhow::{Context as _, Result};
use windows::{
    core::{w, Interface as _, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        UI::{
            TextServices::ITfTextInputProcessor,
            WindowsAndMessaging::{
                ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow,
                GetWindowLongPtrW, KillTimer, PostMessageW, RegisterClassExW,
                RegisterWindowMessageW, SetTimer, SetWindowLongPtrW, GWLP_USERDATA, HWND_MESSAGE,
                MSGFLT_ALLOW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_TIMER, WNDCLASSEXW,
            },
        },
    },
};

use crate::globals::DllModule;

use super::factory::TextServiceFactory;

const CLASS_NAME: PCWSTR = w!("KuzuKeyRewriteNotify");
/// 案が届いた
const WM_UPDATES: u32 = WM_APP + 1;
/// ボタンを出す位置が読めた（WPARAM = 世代）
pub const WM_BAR_READY: u32 = WM_APP + 2;
/// ボタンが押された（WPARAM = 世代）
pub const WM_BAR_CLICK: u32 = WM_APP + 3;
/// 言い換えの対象が変わった（WPARAM = 一覧の世代）
pub const WM_REWRITE_LEAVE: u32 = WM_APP + 4;
/// 取り込めないときのやり直し
const TIMER_RETRY: usize = 1;
/// ボタンを出すまでの待ち
pub const TIMER_DELAY: usize = 2;
/// 出しているボタンの見張り
pub const TIMER_WATCH: usize = 3;
/// 言い換えの対象の見張り
pub const TIMER_REWRITE: usize = 4;
/// 取り込めないときに、やり直すまでの時間
const RETRY_MILLIS: u32 = 50;

/// ui.exe が、クリックで選ばれた候補を知らせるメッセージ。登録できなければ、クリックは使わない。
pub fn choose_message() -> Option<u32> {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    let message =
        *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("KuzuKeyChooseCandidate")) });
    (message != 0).then_some(message)
}

/// 窓は `ITfTextInputProcessor` への参照を持つので、`release()` で捨てて循環を切る。
#[derive(Debug)]
pub struct RewriteWindow {
    hwnd: HWND,
}

impl RewriteWindow {
    pub fn new(this: ITfTextInputProcessor) -> Result<Self> {
        let instance = HINSTANCE::from(DllModule::hinst()?);
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        // 登録済みなら失敗するが、そのまま使える。登録できていなければ、窓の作成が失敗する
        unsafe { RegisterClassExW(&class) };

        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                CLASS_NAME,
                None,
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance),
                None,
            )
        }
        .context("Failed to create the notification window")?;

        // 昇格したアプリでは、昇格していない ui からの選択を通すのに要る。この窓のこのメッセージだけを
        // 許す。AppContainer などの低い整合性では失敗するが、そこでは要らない
        if let Some(message) = choose_message() {
            if let Err(error) =
                unsafe { ChangeWindowMessageFilterEx(hwnd, message, MSGFLT_ALLOW, None) }
            {
                tracing::debug!("Failed to allow the choice message: {error:?}");
            }
        }

        let this = Box::into_raw(Box::new(this));
        // 32 ビットでは引数の型が `i32` になる
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, this as _) };
        Ok(Self { hwnd })
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// どのスレッドからでも呼べる通知。窓を捨てた後は何も起きない。
    pub fn notifier(&self) -> impl Fn() + Send + Sync + 'static {
        let hwnd = self.hwnd.0 as isize;
        move || {
            let hwnd = HWND(hwnd as *mut std::ffi::c_void);
            post(hwnd, WM_UPDATES, 0);
        }
    }
}

/// 通知の窓へ送る。
pub fn post(hwnd: HWND, message: u32, wparam: usize) {
    if let Err(error) = unsafe { PostMessageW(Some(hwnd), message, WPARAM(wparam), LPARAM(0)) } {
        tracing::debug!("Failed to notify the rewrite window: {error:?}");
    }
}

pub fn set_timer(hwnd: HWND, id: usize, millis: u32) {
    if unsafe { SetTimer(Some(hwnd), id, millis, None) } == 0 {
        tracing::warn!("Failed to set a timer");
    }
}

pub fn kill_timer(hwnd: HWND, id: usize) {
    // 無ければ失敗するだけ
    let _ = unsafe { KillTimer(Some(hwnd), id) };
}

impl Drop for RewriteWindow {
    fn drop(&mut self) {
        let this = unsafe { SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0) };
        if let Err(error) = unsafe { DestroyWindow(self.hwnd) } {
            tracing::warn!("Failed to destroy the notification window: {error:?}");
        }
        if this != 0 {
            // SAFETY: `new` で `into_raw` した値で、USERDATA から外したので 1 回だけ戻す
            drop(unsafe { Box::from_raw(this as *mut ITfTextInputProcessor) });
        }
    }
}

/// 届いた分を取り込む。取り込めなければ、後でやり直す。
fn take_updates(hwnd: HWND, factory: &TextServiceFactory) {
    kill_timer(hwnd, TIMER_RETRY);
    if factory.apply_rewrite_updates() {
        set_timer(hwnd, TIMER_RETRY, RETRY_MILLIS);
    }
}

/// この窓のメッセージなら処理して `true`。
fn dispatch(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    let choose = choose_message() == Some(message);
    let known = matches!(
        message,
        WM_UPDATES | WM_BAR_READY | WM_BAR_CLICK | WM_REWRITE_LEAVE | WM_TIMER
    );
    if !choose && !known {
        return false;
    }
    let this = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const ITfTextInputProcessor;
    // SAFETY: 0 でなければ、`Drop` が外すまで生きている。処理中に窓が捨てられてもよいように複製する
    let Some(this) = (unsafe { this.as_ref() }).cloned() else {
        return true;
    };
    let factory = match this.cast_object::<TextServiceFactory>() {
        Ok(factory) => factory,
        Err(error) => {
            tracing::warn!("Failed to reach the text service: {error:?}");
            return true;
        }
    };
    // 世代は `u32` で送る
    let generation = wparam.0 as u32;
    match message {
        WM_UPDATES => take_updates(hwnd, &factory),
        WM_BAR_READY => factory.on_bar_ready(generation),
        WM_BAR_CLICK => factory.on_bar_click(generation),
        WM_REWRITE_LEAVE => factory.on_rewrite_leave(generation),
        WM_TIMER => match wparam.0 {
            TIMER_RETRY => take_updates(hwnd, &factory),
            TIMER_DELAY => {
                kill_timer(hwnd, TIMER_DELAY);
                factory.on_bar_delay();
            }
            TIMER_WATCH => factory.on_bar_watch(hwnd),
            TIMER_REWRITE => factory.on_rewrite_watch(hwnd),
            _ => {}
        },
        _ => factory.on_candidate_click(generation, lparam.0),
    }
    true
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    crate::guard::value(LRESULT(0), || {
        if dispatch(hwnd, message, wparam, lparam) {
            LRESULT(0)
        } else {
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
    })
}
