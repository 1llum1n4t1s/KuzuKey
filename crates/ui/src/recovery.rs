//! WebView2 のプロセスが落ちたときの作り直し。
//!
//! 描画・browser プロセスの終了は放っておくと戻らず、候補ウィンドウが出ないままになる。
//! ui を終了すると client がつながれなくなり IME 全体が使えないので、WebView だけを作り直す。

use std::time::{Duration, Instant};

use tao::event_loop::EventLoopProxy;
use webview2_com::{
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    },
    ProcessFailedEventHandler,
};
use wry::{WebView, WebViewExtWindows as _};

use crate::UserEvent;

/// この時間内に作り直すのは `MAX_RESTARTS` 回まで（落ち続けるときに、作り直しを繰り返さない）。
const RESTART_WINDOW: Duration = Duration::from_secs(60);
const MAX_RESTARTS: usize = 3;

#[derive(Debug, Clone, Copy)]
pub enum Page {
    Candidate,
    Indicator,
}

/// 直近に作り直した時刻。
#[derive(Default)]
pub struct Restarts(Vec<Instant>);

impl Restarts {
    /// `now` に作り直してよければ、回数に数えて true。
    fn allow(&mut self, now: Instant) -> bool {
        self.0.retain(|at| now.duration_since(*at) < RESTART_WINDOW);
        let allowed = self.0.len() < MAX_RESTARTS;
        if allowed {
            self.0.push(now);
        }
        allowed
    }
}

/// `webview` のプロセスが落ちたら `UserEvent::WebViewFailed` を送る。登録できなくても表示は続ける。
pub fn watch(webview: &WebView, page: Page, proxy: EventLoopProxy<UserEvent>) {
    let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        if let Some(args) = args {
            unsafe { args.ProcessFailedKind(&mut kind)? };
        }
        // GPU などの補助プロセスは WebView2 が自分で戻す
        if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
            || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
        {
            let _ = proxy.send_event(UserEvent::WebViewFailed(page));
        }
        Ok(())
    }));
    let mut token = 0;
    if let Err(error) = unsafe { webview.webview().add_ProcessFailed(&handler, &mut token) } {
        shared::log_error!("Failed to watch the {page:?} webview: {error}");
    }
}

/// プロセスが落ちた `slot` の WebView を捨てて、`build` で作り直す。
pub fn rebuild(
    slot: &mut Option<WebView>,
    restarts: &mut Restarts,
    page: Page,
    build: impl FnOnce() -> anyhow::Result<WebView>,
) {
    // 古いものの破棄は親の窓の subclass を外すので、新しいものを作る前に済ませる
    drop(slot.take());
    if !revive(slot, restarts, page, build) {
        shared::log_error!("Giving up on the {page:?} webview after repeated failures");
    }
}

/// WebView が無ければ、回数の上限内で 1 回だけ作る。上限に達して試さなかったら false。
/// 失敗や打ち切りの後も、次に表示するときに呼び直して復帰する。
pub fn revive(
    slot: &mut Option<WebView>,
    restarts: &mut Restarts,
    page: Page,
    build: impl FnOnce() -> anyhow::Result<WebView>,
) -> bool {
    if slot.is_some() {
        return true;
    }
    if !restarts.allow(Instant::now()) {
        return false;
    }
    shared::log_error!("Recreating the {page:?} webview");
    match build() {
        Ok(webview) => *slot = Some(webview),
        Err(error) => shared::log_error!("Failed to recreate the {page:?} webview: {error:#}"),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restarts_are_refused_after_three_and_allowed_again_later() {
        let mut restarts = Restarts::default();
        let start = Instant::now();
        for _ in 0..MAX_RESTARTS {
            assert!(restarts.allow(start));
        }
        assert!(!restarts.allow(start + RESTART_WINDOW - Duration::from_secs(1)));
        assert!(restarts.allow(start + RESTART_WINDOW));
    }
}
