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
        .with_custom_protocol(
            appearance::FONT_SCHEME.to_string(),
            appearance::asset_protocol,
        )
        .with_initialization_script(&appearance::initialization_script(appearance))
        .with_html(html())
        .build(&window)
        .context("Failed to create webview")?;

    Ok(webview)
}

fn html() -> String {
    [appearance::PAGE_HEAD, PAGE].concat()
}

const PAGE: &str = r##"                <style>
                    body, html {
                        height: 100%;
                    }
                    body {
                        box-sizing: border-box;
                    }

                    main {
                        width: 100%;
                        height: 100%;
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
                        applyThemeAndFont(appearance);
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
        </html>"##;
