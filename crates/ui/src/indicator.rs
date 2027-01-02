use anyhow::Result;
use tao::{dpi::LogicalSize, event_loop::EventLoop, window::Window};
use wry::{WebViewBuilder, WebViewBuilderExtWindows};

use shared::AppearanceConfig;

use crate::{appearance, utils::popup_window, UserEvent};

pub const INDICATOR_SIZE: f64 = 90.0;

pub fn create_indicator_window(event_loop: &EventLoop<UserEvent>) -> Result<Window> {
    popup_window(
        event_loop,
        "Indicator",
        Some(LogicalSize::new(INDICATOR_SIZE, INDICATOR_SIZE)),
    )
}

pub fn create_indicator_webview<'a>(appearance: &AppearanceConfig) -> Result<WebViewBuilder<'a>> {
    let webview_builder = WebViewBuilder::new()
        .with_transparent(true)
        .with_default_context_menus(false)
        .with_custom_protocol(
            appearance::FONT_SCHEME.to_string(),
            appearance::asset_protocol,
        )
        .with_initialization_script(appearance::initialization_script(appearance))
        .with_html(html());

    Ok(webview_builder)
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
                        font-weight: var(--kz-weight, 400);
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
                        postPanels();
                    }

                    function postPanels() {
                        window.ipc.postMessage(JSON.stringify({ type: 'panels', panels: glassPanels() }));
                    }
                    window.addEventListener('resize', postPanels);

                    window.addEventListener('DOMContentLoaded', () => {
                        if (window.__appearance) {
                            setAppearance(window.__appearance);
                        }
                        // これより前に送られた内容は届いていないので、送り直してもらう
                        window.ipc.postMessage(JSON.stringify({ type: 'ready' }));
                    });
                </script>
            </head>
            <body style="margin: 0;">
                <main>
                    あ
                </main>
            </body>
        </html>"##;
