use anyhow::{Context as _, Result};
use tao::{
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
use wry::WebViewBuilder;

use shared::AppearanceConfig;

use crate::{appearance, UserEvent};

pub fn create_candidate_window(event_loop: &EventLoop<UserEvent>) -> Result<Window> {
    let window = WindowBuilder::new()
        .with_decorations(false)
        .with_title("CandidateList")
        .with_focused(false)
        .with_visible(false)
        .with_undecorated_shadow(false)
        .with_transparent(true)
        .build(&event_loop)
        .context("Failed to create window")?;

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

pub fn create_candidate_webview<'a>(appearance: &AppearanceConfig) -> Result<WebViewBuilder<'a>> {
    let webview_builder = WebViewBuilder::new()
    .with_transparent(true)
    .with_custom_protocol(appearance::FONT_SCHEME.to_string(), appearance::font_protocol)
    .with_initialization_script(&appearance::initialization_script(appearance))
    .with_html(
        r##"
        <html>
            <head>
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
                        overscroll-behavior: none;
                    }
                    body {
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
                        padding: 6px;
                        border: 1px solid var(--kz-hairline);
                        border-radius: 12px;
                        background-color: var(--kz-surface);
                        box-sizing: border-box;
                        display: flex;
                        flex-direction: column;
                    }
                    ol {
                        margin: 0;
                        padding: 0;
                        flex: 1;
                        overflow-y: auto;
                        scroll-snap-type: y proximity;
                        list-style-position: inside;
                        list-style-type: none;
                        counter-reset: number 0;
                        user-select: none;
                        cursor: pointer;
                    }
                    ol::-webkit-scrollbar { width: 5px; }
                    ol::-webkit-scrollbar-thumb {
                        background-color: var(--kz-scroll);
                        border-radius: 10px;
                    }
                    li {
                        padding: 0.5rem 0.625rem;
                        font-size: var(--kz-size);
                        line-height: 1.3;
                        border-radius: 8px;
                        display: flex;
                        align-items: center;
                        scroll-snap-align: start;
                    }
                    li::before {
                        content: counter(number);
                        counter-increment: number 1;
                        color: var(--kz-secondary);
                        font-weight: 700;
                        font-size: calc(var(--kz-size) * 0.83);
                        font-variant-numeric: tabular-nums;
                        margin: 0 0.75rem 0 0;
                        width: 0.75rem;
                    }
                    li[data-selected] {
                        background-color: var(--kz-accent);
                        color: var(--kz-on-accent);
                        margin-right: 5px;
                    }
                    li[data-selected]::before {
                        color: var(--kz-on-accent-secondary);
                    }
                    footer {
                        display: flex;
                        justify-content: space-between;
                        align-items: center;
                        padding: 8px 10px 4px 10px;
                        margin-top: 4px;
                        border-top: 1px solid var(--kz-separator);
                        color: var(--kz-secondary);
                        font-size: calc(var(--kz-size) * 0.89);
                        user-select: none;
                    }
                </style>
                <script>
                    function updateCandidates(candidates) {
                        const candidateList = document.getElementById('candidate-list');

                        const existingItems = Array.from(candidateList.children);

                        candidates.forEach((candidate, index) => {
                            if (existingItems[index]) {
                                existingItems[index].textContent = candidate;
                            } else {
                                const li = document.createElement('li');
                                li.textContent = candidate;
                                candidateList.appendChild(li);
                            }
                        });

                        while (existingItems.length > candidates.length) {
                            candidateList.removeChild(existingItems.pop());
                        }
                    }

                    function updateSelection(index) {
                        const candidateList = document.getElementById('candidate-list');
                        const selected = candidateList.querySelector('[data-selected]');
                        if (selected) {
                            selected.removeAttribute('data-selected');
                        }
                        
                        candidateList.children[index].setAttribute('data-selected', '');
                        
                        const itemHeight = candidateList.children[0].offsetHeight;
                        const visibleItems = Math.floor(candidateList.clientHeight / itemHeight);
                        
                        const groupSize = 5;
                        const groupIndex = Math.floor(index / groupSize);
                        const scrollToIndex = groupIndex * groupSize;
                        
                        if (index === scrollToIndex || !isElementInView(candidateList.children[index], candidateList)) {
                            candidateList.children[scrollToIndex].scrollIntoView({ behavior: "instant", block: "start", inline: "start" });
                        }
                    }
                    
                    function isElementInView(element, container) {
                        const containerRect = container.getBoundingClientRect();
                        const elementRect = element.getBoundingClientRect();
                        
                        return (
                            elementRect.top >= containerRect.top &&
                            elementRect.bottom <= containerRect.bottom
                        );
                    }

                    function adjustWindowSize() {
                        const candidateList = document.getElementById('candidate-list');

                        // 表示中の候補は消さずに、測定用の行を1つだけ足して高さを測る
                        const probe = document.createElement('li');
                        probe.textContent = 'Item';
                        candidateList.appendChild(probe);
                        const itemHeight = probe.offsetHeight;
                        candidateList.removeChild(probe);

                        const footer = document.querySelector('footer');
                        const main = document.querySelector('main');
                        const body = document.body;

                        // 5件ぶんの高さ
                        const candidateListHeight = itemHeight * 5;
                        const footerHeight = footer.offsetHeight;
                        const mainPadding = parseInt(window.getComputedStyle(main).paddingTop) +
                                           parseInt(window.getComputedStyle(main).paddingBottom);
                        const bodyPadding = parseInt(window.getComputedStyle(body).paddingTop) +
                                          parseInt(window.getComputedStyle(body).paddingBottom);

                        const totalHeight = candidateListHeight + footerHeight + mainPadding + bodyPadding;

                        window.ipc.postMessage(JSON.stringify({
                            type: 'resize',
                            height: totalHeight
                        }));
                    }

                    // フォントと文字の大きさを反映する。大きさが変わると行の高さも変わるので、窓の高さを測り直す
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
                        root.style.setProperty('--kz-font', list);
                        root.style.setProperty('--kz-size', appearance.size + 'px');
                        const done = () => setTimeout(adjustWindowSize, 20);
                        if (document.fonts && document.fonts.ready) {
                            document.fonts.ready.then(done);
                        } else {
                            done();
                        }
                    }

                    window.addEventListener('DOMContentLoaded', () => {
                        if (window.__appearance) {
                            setAppearance(window.__appearance);
                        } else {
                            setTimeout(adjustWindowSize, 50); // Small delay to ensure rendering is complete
                        }
                    });
                </script>
            </head>
            <body style="margin: 0;">
                <main>
                    <ol id="candidate-list">
                    </ol>
                    <footer>
                        <svg width="20" height="14" viewBox="0 0 22 16" fill="none" xmlns="http://www.w3.org/2000/svg">
                            <path d="M3.5 8C4.59202 9.04403 7.54398 10.3978 13.5068 9.93754M1.25349 5.39919C2.77722 0.413397 8.08911 0.79692 10.9673 1.24436C14.2687 1.71311 20.8969 3.82675 20.9985 8.53129C21.1255 14.412 13.1894 15.3069 10.0784 14.9233C6.96748 14.5398 -0.46071 13.0696 1.25349 5.39919Z" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>
                        </svg>
                    </footer>
                </main>
            </body>
        </html>"##,
    );

    Ok(webview_builder)
}
