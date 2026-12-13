use anyhow::{Context as _, Result};
use tao::{
    dpi::LogicalSize,
    event_loop::EventLoop,
    platform::windows::{WindowBuilderExtWindows, WindowExtWindows},
    window::{Window, WindowBuilder},
};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        SetWindowLongW, GWL_EXSTYLE, GWL_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        WS_POPUP,
    },
};
use wry::{WebView, WebViewBuilder};

use shared::AppearanceConfig;

use crate::{appearance, UserEvent};

/// 入力モード表示の窓の一辺（論理 px）。
pub const INDICATOR_SIZE: f64 = 90.0;

pub fn create_indicator_window(event_loop: &EventLoop<UserEvent>) -> Result<Window> {
    let window = WindowBuilder::new()
        .with_decorations(false)
        .with_title("Indicator")
        .with_focused(false)
        .with_visible(false)
        .with_undecorated_shadow(false)
        .with_transparent(true)
        .build(&event_loop)
        .context("Failed to create window")?;

    window.set_inner_size(LogicalSize::new(INDICATOR_SIZE, INDICATOR_SIZE));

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

pub fn create_indicator_webview(window: &Window, appearance: &AppearanceConfig) -> Result<WebView> {
    let webview = WebViewBuilder::new()
        .with_transparent(true)
        .with_custom_protocol(appearance::FONT_SCHEME.to_string(), appearance::font_protocol)
        .with_initialization_script(&appearance::initialization_script(appearance))
        .with_html(
            r##"<!DOCTYPE html>
        <html lang="ja">
            <head>
                <meta charset="utf-8">
                <style>
                    @font-face {
                        font-family: "IBM Plex Sans JP";
                        font-weight: 400;
                        src: url("http://kuzukey.localhost/fonts/IBMPlexSansJP-Regular.woff2") format("woff2");
                        font-display: block;
                    }
                    @font-face {
                        font-family: "IBM Plex Sans JP";
                        font-weight: 700;
                        src: url("http://kuzukey.localhost/fonts/IBMPlexSansJP-Bold.woff2") format("woff2");
                        font-display: block;
                    }
                    /* 配色は light-dark() で持つ。自動はシステムの設定（color-scheme）に従い、ライト・ダークは html の data-theme で固定する。 */
                    :root {
                        color-scheme: light dark;
                        --kz-font: "IBM Plex Sans JP", "Yu Gothic UI", "Meiryo UI", sans-serif;
                        --kz-size: 14px;
                        --kz-surface: light-dark(#FFFFFF, #1C1C1E);
                        --kz-hairline: light-dark(rgba(0, 0, 0, 0.10), rgba(255, 255, 255, 0.12));
                        --kz-label: light-dark(#1D1D1F, #F5F5F7);
                        --kz-secondary: light-dark(rgba(60, 60, 67, 0.72), rgba(235, 235, 245, 0.60));
                        --kz-separator: light-dark(rgba(60, 60, 67, 0.14), rgba(84, 84, 88, 0.55));
                        --kz-accent: light-dark(#0071E3, #0A6CFF);
                        --kz-on-accent: #FFFFFF;
                        --kz-on-accent-secondary: rgba(255, 255, 255, 0.94);
                        --kz-scroll: light-dark(rgba(0, 0, 0, 0.28), rgba(255, 255, 255, 0.32));
                        --kz-shadow: light-dark(rgba(0, 0, 0, 0.20), rgba(0, 0, 0, 0.55));
                    }
                    :root[data-theme="light"] { color-scheme: light; }
                    :root[data-theme="dark"] { color-scheme: dark; }
                    body, html {
                        height: 100%;
                        overflow: hidden;
                        overscroll-behavior: none;
                    }
                    body {
                        box-sizing: border-box;
                        margin: 0;
                        padding: 7px;
                        font-family: var(--kz-font);
                        color: var(--kz-label);
                        -webkit-font-smoothing: antialiased;
                        filter: drop-shadow(0 2px 5px var(--kz-shadow));
                    }

                    main {
                        width: 100%;
                        height: 100%;
                        border: 1px solid var(--kz-hairline);
                        border-radius: 12px;
                        background-color: var(--kz-surface);
                        box-sizing: border-box;
                        display: flex;
                        justify-content: center;
                        align-items: center;
                        font-size: 26px;
                        font-weight: 400;
                        user-select: none;
                    }
                </style>
                <script>
                    function updateInputMethod(text) {
                        document.querySelector('main').innerText = text;
                    }

                    // フォントと配色を反映する（表示は小さな窓に収まる固定の大きさのまま）
                    function setAppearance(appearance) {
                        const root = document.documentElement;
                        if (appearance.theme === 'light' || appearance.theme === 'dark') {
                            root.setAttribute('data-theme', appearance.theme);
                        } else {
                            root.removeAttribute('data-theme');
                        }
                        const family = String(appearance.family || '').replace(/["\\]/g, '');
                        const list = (family ? '"' + family + '", ' : '') +
                            '"IBM Plex Sans JP", "Yu Gothic UI", "Meiryo UI", sans-serif';
                        document.documentElement.style.setProperty('--kz-font', list);
                    }

                    window.addEventListener('DOMContentLoaded', () => {
                        if (window.__appearance) {
                            setAppearance(window.__appearance);
                        }
                    });
                </script>
            </head>
            <body style="margin: 0;">
                <main>
                    あ
                </main>
            </body>
        </html>"##,
        )
        .build(&window)
        .context("Failed to create webview")?;

    Ok(webview)
}
