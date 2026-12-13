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

use shared::{AppearanceConfig, CANDIDATE_PAGE_SIZE};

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
    .with_initialization_script(format!("window.__pageSize = {CANDIDATE_PAGE_SIZE};"))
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
                        --kz-shadow: light-dark(rgba(0, 0, 0, 0.20), rgba(0, 0, 0, 0.55));
                    }
                    :root[data-theme="light"] { color-scheme: light; }
                    :root[data-theme="dark"] { color-scheme: dark; }
                    body, html {
                        /* 窓の大きさを合わせる前の一瞬に、スクロールバーを出さない */
                        overflow: hidden;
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

                    /* 窓の今の大きさに左右されないよう、中身の幅と高さにする（測った値で窓を合わせる）。
                       下限は窓の幅 225px から body の余白を引いた値。上限はモニターの作業領域。 */
                    main {
                        width: max-content;
                        min-width: 211px;
                        max-width: var(--kz-max-width, none);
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
                        list-style-type: none;
                        counter-reset: number 0;
                        user-select: none;
                    }
                    li {
                        padding: 0.5rem 0.625rem;
                        font-size: var(--kz-size);
                        line-height: 1.3;
                        border-radius: 8px;
                        display: flex;
                        align-items: center;
                    }
                    li span {
                        min-width: 0;
                        overflow: hidden;
                        white-space: nowrap;
                        text-overflow: ellipsis;
                    }
                    /* 最後のページの空き行。高さだけを保つ */
                    li[data-filler] {
                        visibility: hidden;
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
                        flex: none;
                    }
                    /* 番号で選べないときは出さない。列の幅は保ち、文字の位置をずらさない */
                    ol:not([data-selecting]) li::before {
                        visibility: hidden;
                    }
                    li[data-selected] {
                        background-color: var(--kz-accent);
                        color: var(--kz-on-accent);
                    }
                    li[data-selected]::before {
                        color: var(--kz-on-accent);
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
                    #position {
                        font-variant-numeric: tabular-nums;
                        margin-left: 12px;
                    }
                </style>
                <script>
                    const PAGE_SIZE = window.__pageSize;
                    let candidates = [];
                    // 負の値は、選択モードではない（ライブ変換の入力中は数字キーが入力になる）
                    let selection = -1;
                    // server 側の内容の番号。大きさと一緒に返し、窓がどの内容に合っているかを伝える
                    let seq = 0;

                    // 選択中の候補を含むページだけを描く。総件数が 1 ページ以上なら、最後のページも同じ行数にする
                    function render() {
                        const total = candidates.length;
                        const selecting = selection >= 0;
                        const start = selecting ? Math.floor(selection / PAGE_SIZE) * PAGE_SIZE : 0;
                        const rows = Math.min(total, PAGE_SIZE);
                        const items = [];
                        for (let index = start; index < start + rows; index++) {
                            const li = document.createElement('li');
                            const text = document.createElement('span');
                            if (index < total) {
                                text.textContent = candidates[index];
                                if (index === selection) {
                                    li.setAttribute('data-selected', '');
                                }
                            } else {
                                li.setAttribute('data-filler', '');
                                text.textContent = ' ';
                            }
                            li.appendChild(text);
                            items.push(li);
                        }
                        const list = document.getElementById('candidate-list');
                        list.toggleAttribute('data-selecting', selecting);
                        list.replaceChildren(...items);
                        document.getElementById('position').textContent =
                            !total ? '' : selecting ? (selection + 1) + '/' + total : String(total);
                        postSize();
                    }

                    // 中身の大きさ（body の余白込み）を返し、窓を合わせてもらう
                    function postSize() {
                        const rect = document.querySelector('main').getBoundingClientRect();
                        const body = window.getComputedStyle(document.body);
                        window.ipc.postMessage(JSON.stringify({
                            type: 'resize',
                            width: Math.ceil(rect.width + parseFloat(body.paddingLeft) + parseFloat(body.paddingRight)),
                            height: Math.ceil(rect.height + parseFloat(body.paddingTop) + parseFloat(body.paddingBottom)),
                            seq: seq
                        }));
                    }

                    function updateCandidates(next, id) {
                        candidates = next;
                        selection = -1;
                        seq = id;
                        render();
                    }

                    function updateSelection(index, id) {
                        seq = id;
                        if (index < candidates.length) {
                            selection = index;
                        }
                        render();
                    }

                    function setSeq(id) {
                        seq = id;
                    }

                    // 窓の幅の上限（モニターの作業領域）。超える候補は省略記号にする
                    function setMaxWidth(width) {
                        const body = window.getComputedStyle(document.body);
                        const inner = width - parseFloat(body.paddingLeft) - parseFloat(body.paddingRight);
                        document.documentElement.style.setProperty('--kz-max-width', inner + 'px');
                        postSize();
                    }

                    // フォントと文字の大きさを反映する。大きさが変わると行の高さも変わるので、窓の大きさを測り直す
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
                        render();
                    }

                    // フォントは使われてから読み込まれるので、読み終えたら測り直す
                    document.fonts.addEventListener('loadingdone', postSize);

                    window.addEventListener('DOMContentLoaded', () => {
                        if (window.__appearance) {
                            setAppearance(window.__appearance);
                        } else {
                            render();
                        }
                        // これより前に送られた内容は届いていないので、送り直してもらう
                        window.ipc.postMessage(JSON.stringify({ type: 'ready' }));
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
                        <span id="position"></span>
                    </footer>
                </main>
            </body>
        </html>"##,
    );

    Ok(webview_builder)
}
