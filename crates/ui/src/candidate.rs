use anyhow::Result;
use tao::{event_loop::EventLoop, window::Window};
use wry::{WebViewBuilder, WebViewBuilderExtWindows};

use shared::{AppearanceConfig, CANDIDATE_PAGE_SIZE};

use crate::{appearance, utils::popup_window, UserEvent};

pub fn create_candidate_window(event_loop: &EventLoop<UserEvent>) -> Result<Window> {
    popup_window(event_loop, "CandidateList", None)
}

pub fn create_candidate_webview<'a>(appearance: &AppearanceConfig) -> Result<WebViewBuilder<'a>> {
    let webview_builder = WebViewBuilder::new()
        .with_transparent(true)
        .with_default_context_menus(false)
        .with_custom_protocol(
            appearance::FONT_SCHEME.to_string(),
            appearance::asset_protocol,
        )
        .with_initialization_script(appearance::initialization_script(appearance))
        .with_initialization_script(format!("window.__pageSize = {CANDIDATE_PAGE_SIZE};"))
        .with_html(html());

    Ok(webview_builder)
}

fn html() -> String {
    [appearance::PAGE_HEAD, PAGE].concat()
}

const PAGE: &str = r##"                <style>
                    :root {
                        --kz-size: 14px;
                    }
                    /* 窓の今の大きさに左右されないよう、中身の幅と高さにする（測った値で窓を合わせる）。
                       下限は窓の幅 225px から body の余白を引いた値。上限はモニターの作業領域。 */
                    /* 候補の一覧（main）と、その右の語釈（#gloss）を横に並べる。窓はこの枠に合わせる */
                    #frame {
                        width: max-content;
                        max-width: var(--kz-max-width, none);
                        display: flex;
                        align-items: stretch;
                        gap: 4px;
                    }
                    main {
                        flex: 0 1 auto;
                        width: max-content;
                        min-width: 211px;
                        padding: 6px;
                        display: flex;
                        flex-direction: column;
                    }
                    /* 候補の列。広げていないときは 1 列 */
                    #candidate-list {
                        display: flex;
                        align-items: flex-start;
                        gap: 4px;
                    }
                    ol {
                        flex: 1 1 auto;
                        min-width: 0;
                        margin: 0;
                        padding: 0;
                        list-style-type: none;
                        counter-reset: number 0;
                        user-select: none;
                    }
                    li {
                        overflow: clip;
                        padding: 0.5rem 0.625rem;
                        font-size: var(--kz-size);
                        line-height: 1.3;
                        border-radius: var(--kz-item-radius);
                        display: flex;
                        align-items: center;
                    }
                    li span {
                        min-width: 0;
                        overflow: hidden;
                        white-space: nowrap;
                        text-overflow: ellipsis;
                    }
                    li span.width {
                        flex: none;
                        margin-left: auto;
                        padding-left: 0.75rem;
                        color: var(--kz-secondary);
                        font-size: calc(var(--kz-size) * 0.83);
                    }
                    li[data-selected] span.width {
                        color: var(--kz-on-accent);
                    }
                    /* 校正支援が足した候補の説明（「ら抜きの訂正」） */
                    li span.note {
                        flex: none;
                        margin-left: auto;
                        padding-left: 0.75rem;
                        color: var(--kz-note);
                        font-size: calc(var(--kz-size) * 0.83);
                    }
                    li span.width + span.note,
                    li span.note + span.width {
                        margin-left: 0;
                    }
                    li[data-selected] span.note {
                        color: var(--kz-on-accent);
                    }
                    /* 覚えた候補の記憶を消すボタン。指したときだけ出す。幅は常に取り、出したときに窓から右端がはみ出さないようにする */
                    li button.forget {
                        display: inline-flex;
                        visibility: hidden;
                        position: relative;
                        flex: none;
                        margin: -0.5rem -0.375rem -0.5rem 0.5rem;
                        padding: 0;
                        width: 1.5em;
                        height: 1.5em;
                        border: none;
                        border-radius: 6px;
                        background: transparent;
                        color: inherit;
                        font: inherit;
                        line-height: 1;
                        cursor: pointer;
                        align-items: center;
                        justify-content: center;
                    }
                    li:not(:has(span.width, span.note)) button.forget {
                        margin-left: auto;
                    }
                    /* ×のある行と無い行で、説明と幅の表示の右端をそろえる（×の幅と左右の余白の分） */
                    ol:has(button.forget) li:not(:has(button.forget)) span:is(.width, .note):last-child {
                        margin-right: calc(var(--kz-size) * 1.5 + 0.125rem);
                    }
                    /* 押し損ねないよう、見た目より広く、行の上下と右の端まで押せるようにする（はみ出した分は、下の行に掛からないよう li で切る） */
                    li button.forget::after {
                        content: "";
                        position: absolute;
                        inset: -1rem -0.25rem -1rem -1rem;
                    }
                    li:hover button.forget {
                        visibility: visible;
                    }
                    li button.forget:hover {
                        background-color: var(--kz-separator);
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
                        /* 文字を大きくしたときに、番号が後ろの余白にはみ出して候補に付かないようにする */
                        width: max(0.75rem, 1ch);
                        flex: none;
                    }
                    #candidate-list[data-expanded] ol {
                        min-width: calc(var(--kz-size) * 7);
                    }
                    /* 番号で選べないときは出さない。列の幅は保ち、文字の位置をずらさない */
                    ol:not([data-selecting]) li::before {
                        visibility: hidden;
                    }
                    li[data-selected] {
                        background-color: var(--kz-accent);
                        background-image: var(--kz-accent-image);
                        color: var(--kz-on-accent);
                    }
                    li[data-selected]::before {
                        color: var(--kz-on-accent);
                    }
                    /* コントラスト テーマでは背景の色が消えるので、選んでいる行をシステムの選択の色で示す */
                    @media (forced-colors: active) {
                        li[data-selected] {
                            --kz-on-accent: HighlightText;
                            forced-color-adjust: none;
                            background: Highlight;
                        }
                        li[data-selected] button.forget:hover {
                            background: transparent;
                            outline: 1px solid;
                        }
                    }
                    /* クリックで選べる一覧（言い換え）のときだけ、行を押せる見た目にする */
                    #candidate-list[data-choosable] li[data-index] {
                        cursor: pointer;
                    }
                    #candidate-list[data-choosable] li[data-index]:not([data-selected]):hover {
                        background-color: var(--kz-separator);
                    }
                    /* 選んでいる候補の語釈。一覧の右に別の面として出す。載っていない候補を選んでいる間は出さない。
                       高さは一覧に合わせ、語釈の長さで窓を伸ばさない */
                    #gloss {
                        display: none;
                        /* 幅が足りないときは、一覧より先に縮める */
                        flex: 0 10 auto;
                        /* 長い語釈（導入の段落・用例）を読みやすい幅（1 行 約 25 字）にする。一覧より先に縮むので、窓の幅の上限は超えない */
                        width: calc(var(--kz-size) * 26);
                        min-width: calc(var(--kz-size) * 8);
                        min-height: calc(var(--kz-size) * 9);
                        contain: size;
                        /* 入りきらない語義は、ホイールで読む */
                        overflow-y: auto;
                        overflow-x: hidden;
                        scrollbar-width: thin;
                        scrollbar-color: var(--kz-separator) transparent;
                        overscroll-behavior: contain;
                        box-sizing: border-box;
                        padding: 10px 12px;
                        border: var(--kz-frame) solid var(--kz-hairline);
                        border-radius: var(--kz-radius);
                        background-color: var(--kz-panel);
                        background-image: var(--kz-panel-image);
                        box-shadow: var(--kz-panel-shadow);
                        font-size: calc(var(--kz-size) * 0.93);
                        line-height: 1.6;
                        user-select: none;
                    }
                    #frame[data-gloss] #gloss {
                        display: block;
                    }
                    /* 言い換えの案の箱。語釈と同じ面に、全文と「置き換える」ボタンを出す。文章の長さに合わせて窓を伸ばす */
                    #frame[data-detail] #gloss {
                        display: flex;
                        flex-direction: column;
                        contain: none;
                        width: calc(var(--kz-size) * 30);
                        /* 大きな文字でも、窓の側を決めるときに見込む高さ（ABOVE_RESERVED_HEIGHT）を超えない */
                        min-height: min(calc(var(--kz-size) * 9), 284px);
                        max-height: 284px;
                        overflow: hidden;
                    }
                    #frame[data-detail] #candidate-list {
                        flex: 1 0 auto;
                    }
                    #gloss .result {
                        flex: 1 1 auto;
                        min-height: 0;
                        overflow-y: auto;
                        /* 改行のある案を、そのまま見せる */
                        white-space: pre-wrap;
                        overflow-wrap: anywhere;
                        scrollbar-width: thin;
                        scrollbar-color: var(--kz-separator) transparent;
                    }
                    #gloss .result[data-pending] {
                        color: var(--kz-secondary);
                    }
                    #gloss button.accept {
                        flex: none;
                        align-self: flex-end;
                        margin-top: 8px;
                        padding: 0.35em 1.1em;
                        border: none;
                        border-radius: var(--kz-item-radius);
                        background-color: var(--kz-accent);
                        background-image: var(--kz-accent-image);
                        color: var(--kz-on-accent);
                        font: inherit;
                        font-weight: 700;
                        cursor: pointer;
                    }
                    #gloss button.accept:hover {
                        filter: brightness(0.95);
                    }
                    /* 続きがある印。面の枠まで消えないよう、中身の下端にだけ重ねる。高さは余白で打ち消し、送れる量を変えない */
                    #gloss[data-clipped]::after {
                        content: "";
                        display: block;
                        position: sticky;
                        /* 面の下と左右の余白まで覆う */
                        bottom: -10px;
                        height: 2.4em;
                        margin: -2.4em -12px 0;
                        background-color: var(--kz-surface);
                        background-image: var(--kz-fade-image);
                        mask-image: linear-gradient(to bottom, transparent, #000 85%);
                        pointer-events: none;
                    }
                    #gloss .entry {
                        display: flow-root;
                    }
                    :root[data-glass] #gloss[data-clipped]::after {
                        background: none;
                    }
                    :root[data-glass] #gloss[data-clipped] .entry {
                        mask-image: linear-gradient(#000 calc(var(--kz-visible-end) - 2.4em), transparent var(--kz-visible-end));
                    }
                    #gloss .head {
                        font-weight: 700;
                        margin-bottom: 4px;
                        padding-bottom: 4px;
                        border-bottom: 1px solid var(--kz-separator);
                    }
                    #gloss .lemma {
                        margin-left: 0.6em;
                        color: var(--kz-secondary);
                        font-size: 0.86em;
                        font-weight: 400;
                    }
                    #gloss .pos {
                        color: var(--kz-secondary);
                        font-size: 0.86em;
                        font-weight: 700;
                        margin-right: 0.5em;
                    }
                    #gloss .num {
                        color: var(--kz-secondary);
                        font-variant-numeric: tabular-nums;
                        margin-right: 0.4em;
                    }
                    #gloss .sense + .sense {
                        margin-top: 6px;
                    }
                    /* 語義の下に続く、下位の語義と用例。本文より小さく、字下げして区別する */
                    #gloss .sub,
                    #gloss .example {
                        margin-top: 2px;
                        margin-left: 1.4em;
                        font-size: 0.93em;
                        line-height: 1.5;
                    }
                    #gloss .sub::before {
                        content: "・";
                        color: var(--kz-secondary);
                    }
                    #gloss .example {
                        padding-left: 0.6em;
                        border-left: 2px solid var(--kz-separator);
                        color: var(--kz-secondary);
                    }
                    #gloss .label {
                        color: var(--kz-secondary);
                        font-size: 0.86em;
                        font-weight: 700;
                        margin-right: 0.5em;
                    }
                    /* 語全体の説明（類義語・語源）。語義の後ろに、区切り線を挟んで出す */
                    #gloss .extra {
                        margin-top: 8px;
                        padding-top: 6px;
                        border-top: 1px solid var(--kz-separator);
                        font-size: 0.93em;
                        white-space: pre-line;
                    }
                    footer {
                        display: flex;
                        justify-content: space-between;
                        align-items: center;
                        padding: var(--kz-footer-padding);
                        margin: var(--kz-footer-margin);
                        background-color: var(--kz-footer-background);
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
                    // 1 ページの行数。クリックで選べる一覧（言い換え方）は、全部を 1 ページに出す
                    const pageSize = () => choice === null
                        ? window.__pageSize
                        : Math.max(window.__pageSize, candidates.length);
                    // 広げた一覧で、一度に並べる列（ページ）の数
                    const COLUMNS = 4;
                    let candidates = [];
                    // 各候補が学習で覚えた語を含むか
                    let learned = [];
                    // 各候補の語釈（`品詞<TAB>語釈` の行を並べた文章。載っていなければ空）。1 つも載っていなければ空の配列
                    let glosses = [];
                    // 各候補に添える、校正支援の説明（「ら抜きの訂正」。無ければ空）。1 つも無ければ空の配列
                    let notes = [];
                    // 設定の「語釈を表示」
                    let glossEnabled = true;
                    // 負の値は、選択モードではない（ライブ変換の入力中は数字キーが入力になる）
                    let selection = -1;
                    // 一覧を横に広げている
                    let expanded = false;
                    // server 側の内容の番号。大きさと一緒に返し、窓がどの内容に合っているかを伝える
                    let seq = 0;
                    // クリックで選べる一覧の番号。null なら選べない
                    let choice = null;
                    // 語釈の代わりに出す箱（言い換えの案）。null なら語釈
                    let detail = null;
                    // この時刻まで、押し始めを無視する。一覧が出た直後（選択の上のボタンのダブルクリックが
                    // 届く）と、案が出た直後（上に出した一覧は行がずれる）の誤りを防ぐ
                    let ignoreUntil = 0;
                    const IGNORE_AFTER_OPEN = 600;
                    const IGNORE_AFTER_RESULT = 300;
                    // 箱の「置き換える」を知らせる添字。見ている行の分だけ引く
                    const ACCEPT = -1;
                    // 左ボタンで押した行と、そのときの一覧の番号
                    let pressed = null;

                    // 英字・数字・記号は、全角と半角が見分けにくいので、含む候補に幅を添える。文の中の空白と、
                    // 全角しか打たない句読点・かぎ括弧・中黒は、それだけの候補のときに限る
                    const HALF_WIDTH = /[\x21-\x7E\u00A5\uFF61-\uFF65]/;
                    const FULL_WIDTH = /[\uFF01-\uFF60\uFFE5]/;
                    const FULL_ONLY = /^[\u3000-\u3002\u300C\u300D\u30FB]+$/;
                    function widthLabel(text) {
                        const half = HALF_WIDTH.test(text) || text === ' ';
                        const full = FULL_WIDTH.test(text) || FULL_ONLY.test(text);
                        if (half && full) return '(全角・半角)';
                        if (half) return '(半角)';
                        return full ? '(全角)' : '';
                    }

                    // 候補 1 件の行。範囲の外は、高さだけを保つ空き行にする
                    function row(index) {
                        const total = candidates.length;
                        const li = document.createElement('li');
                        const text = document.createElement('span');
                        if (index < total) {
                            li.dataset.index = String(index);
                            text.textContent = candidates[index];
                            if (index === selection) {
                                li.setAttribute('data-selected', '');
                            }
                        } else {
                            li.setAttribute('data-filler', '');
                            text.textContent = '\u00a0';
                        }
                        li.appendChild(text);
                        const label = index < total ? widthLabel(candidates[index]) : '';
                        if (label) {
                            const width = document.createElement('span');
                            width.className = 'width';
                            width.textContent = label;
                            li.appendChild(width);
                        }
                        if (index < total && notes[index]) {
                            const note = document.createElement('span');
                            note.className = 'note';
                            note.textContent = notes[index];
                            li.appendChild(note);
                        }
                        if (index < total && learned[index]) {
                            li.appendChild(forgetButton(index));
                        }
                        return li;
                    }

                    // 選択中の候補を含むページを描く。広げているときは、そのページを含む列の組を横に並べる。
                    // 総件数が 1 ページ以上なら、最後のページも同じ行数にする
                    function render() {
                        const total = candidates.length;
                        const selecting = selection >= 0;
                        const page = selecting ? Math.floor(selection / pageSize()) : 0;
                        const wide = selecting && expanded;
                        const pages = Math.ceil(total / pageSize());
                        const first = wide ? Math.floor(page / COLUMNS) * COLUMNS : page;
                        // 2 組目より後は、列が足りなくても数をそろえて、窓の幅を保つ
                        const count = wide ? Math.min(pages, COLUMNS) : 1;
                        const rows = Math.min(total, pageSize());
                        const columns = [];
                        for (let column = first; total && column < first + count; column++) {
                            const ol = document.createElement('ol');
                            // 番号で選べるのは、選択中の列だけ
                            ol.toggleAttribute('data-selecting', selecting && column === page);
                            for (let index = column * pageSize(); index < column * pageSize() + rows; index++) {
                                ol.appendChild(row(index));
                            }
                            columns.push(ol);
                        }
                        const list = document.getElementById('candidate-list');
                        list.toggleAttribute('data-expanded', wide);
                        list.replaceChildren(...columns);
                        document.getElementById('position').textContent =
                            !total ? '' : selecting ? (selection + 1) + '/' + total : String(total);
                        renderGloss(selecting);
                        postSize();
                    }

                    // 選んでいる候補の語釈を、一覧の右に出す。textContent だけで組み立てる（辞書の文字を HTML として読まない）
                    function renderGloss(selecting) {
                        const box = document.getElementById('gloss');
                        document.getElementById('frame').toggleAttribute('data-detail', detail !== null);
                        if (detail) {
                            document.getElementById('frame').removeAttribute('data-gloss');
                            box.removeAttribute('data-clipped');
                            box.replaceChildren(...detailParts());
                            return;
                        }
                        box.removeAttribute('data-clipped');
                        const lines = String((glossEnabled && selecting && glosses[selection]) || '').split('\n').filter(Boolean);
                        // 先頭の `@言う` は、活用した形から戻した見出しの形
                        const lemma = lines.length && lines[0].startsWith('@') ? lines.shift().slice(1) : '';
                        const head = document.createElement('div');
                        head.className = 'head';
                        head.textContent = candidates[selection];
                        if (lemma) {
                            const note = document.createElement('span');
                            note.className = 'lemma';
                            note.textContent = '原形 ' + lemma;
                            head.appendChild(note);
                        }
                        const entries = lines.map((line) => {
                            const tab = line.indexOf('\t');
                            return tab < 0 ? ['', line] : [line.slice(0, tab), line.slice(tab + 1)];
                        });
                        const parts = [head];
                        // 語義の行（品詞の欄が `~` で始まらない）と、その後ろに続く補足の行（`~例` 用例・`~下` 下位の語義）、
                        // 語全体の説明（`~類` 類義語・`~源` 語源）に分ける。知らない `~` の行は出さない
                        const senses = [];
                        const synonyms = [];
                        const origins = [];
                        for (const [pos, text] of entries) {
                            if (!pos.startsWith('~')) {
                                senses.push({ pos, text, examples: [], subs: [] });
                            } else if (pos === '~類') {
                                synonyms.push(text);
                            } else if (pos === '~源') {
                                origins.push(text);
                            } else if (senses.length && (pos === '~例' || pos === '~下')) {
                                senses[senses.length - 1][pos === '~例' ? 'examples' : 'subs'].push(text);
                            }
                        }
                        // 語義も類義語も語源も無い（載っていない・補足の行だけの）候補では、右の面を出さない
                        const visible = senses.length + synonyms.length + origins.length > 0;
                        document.getElementById('frame').toggleAttribute('data-gloss', visible);
                        if (!visible) {
                            box.replaceChildren();
                            return;
                        }
                        senses.forEach(({ pos, text, examples, subs }, index) => {
                            const sense = document.createElement('div');
                            sense.className = 'sense';
                            const main = document.createElement('div');
                            if (senses.length > 1) {
                                const num = document.createElement('span');
                                num.className = 'num';
                                num.textContent = String(index + 1);
                                main.appendChild(num);
                            }
                            if (pos) {
                                const label = document.createElement('span');
                                label.className = 'pos';
                                label.textContent = pos;
                                main.appendChild(label);
                            }
                            main.append(text);
                            sense.appendChild(main);
                            for (const sub of subs) {
                                const item = document.createElement('div');
                                item.className = 'sub';
                                item.textContent = sub;
                                sense.appendChild(item);
                            }
                            for (const example of examples) {
                                const item = document.createElement('div');
                                item.className = 'example';
                                const label = document.createElement('span');
                                label.className = 'label';
                                label.textContent = '例';
                                item.append(label, example);
                                sense.appendChild(item);
                            }
                            parts.push(sense);
                        });
                        [['類義語', synonyms.join('、')], ['語源', origins.join('\n')]].forEach(([title, text]) => {
                            if (!text) return;
                            const extra = document.createElement('div');
                            extra.className = 'extra';
                            const label = document.createElement('span');
                            label.className = 'label';
                            label.textContent = title;
                            extra.append(label, text);
                            parts.push(extra);
                        });
                        const entry = document.createElement('div');
                        entry.className = 'entry';
                        entry.append(...parts);
                        box.replaceChildren(entry);
                        // 候補を動かしたら、先頭から読ませる
                        box.scrollTop = 0;
                        updateGlossClip();
                    }

                    // 言い換えの案の箱の中身。textContent だけで組み立てる
                    function detailParts() {
                        const head = document.createElement('div');
                        head.className = 'head';
                        head.textContent = detail.title;
                        const result = document.createElement('div');
                        result.className = 'result';
                        result.textContent = detail.text;
                        result.toggleAttribute('data-pending', !detail.acceptable);
                        if (!detail.acceptable) return [head, result];
                        const button = document.createElement('button');
                        button.className = 'accept';
                        button.type = 'button';
                        button.tabIndex = -1;
                        button.textContent = '置き換える';
                        return [head, result, button];
                    }

                    function setDetail(next, id) {
                        if (next && next.acceptable) {
                            ignoreUntil = Math.max(ignoreUntil, performance.now() + IGNORE_AFTER_RESULT);
                        }
                        detail = next;
                        seq = id;
                        render();
                    }

                    // 下にまだ続きがあるときだけ、下端をぼかす
                    function updateGlossClip() {
                        const box = document.getElementById('gloss');
                        box.style.setProperty('--kz-visible-end', (box.scrollTop + box.clientHeight - parseFloat(getComputedStyle(box).paddingTop)) + 'px');
                        box.toggleAttribute('data-clipped', !detail && box.scrollTop + box.clientHeight < box.scrollHeight - 1);
                    }

                    window.addEventListener('DOMContentLoaded', () => {
                        document.getElementById('gloss').addEventListener('scroll', updateGlossClip, { passive: true });
                    });

                    function setChoice(id) {
                        if (id === choice) return;
                        choice = id;
                        pressed = null;
                        if (id !== null) {
                            ignoreUntil = performance.now() + IGNORE_AFTER_OPEN;
                        }
                        document.getElementById('candidate-list').toggleAttribute('data-choosable', id !== null);
                    }

                    // 左ボタンの操作がある行の添字。「置き換える」は負の値、×・空き行・行の外は null
                    function rowIndexAt(event) {
                        const target = event.button === 0 ? document.elementFromPoint(event.clientX, event.clientY) : null;
                        if (target && target.closest('button.accept')) return selection < 0 ? null : ACCEPT - selection;
                        if (!target || target.closest('button')) return null;
                        const li = target.closest('#candidate-list li[data-index]');
                        return li ? Number(li.dataset.index) : null;
                    }

                    // 行は描き直すたびに作り直すので、click でなく、押した行と離した行の添字を比べる
                    // （押している間に案が届いても選べる）
                    window.addEventListener('pointerdown', (event) => {
                        const index = rowIndexAt(event);
                        pressed = choice !== null && index !== null && performance.now() >= ignoreUntil
                            ? { choice, index }
                            : null;
                    });
                    window.addEventListener('pointerup', (event) => {
                        const start = pressed;
                        pressed = null;
                        if (start && start.choice === choice && rowIndexAt(event) === start.index) {
                            window.ipc.postMessage(JSON.stringify({ type: 'choose', choice, index: start.index }));
                        }
                    });
                    window.addEventListener('pointercancel', () => {
                        pressed = null;
                    });
                    window.addEventListener('DOMContentLoaded', () => {
                        // 行やボタンを押しても、入力中のアプリから入力先を移さない
                        document.getElementById('frame').addEventListener('mousedown', (event) => {
                            if (choice !== null) event.preventDefault();
                        });
                    });

                    // 覚えた候補の記憶を消すボタン。押しても入力中のアプリから入力先を移さない
                    function forgetButton(index) {
                        const button = document.createElement('button');
                        button.className = 'forget';
                        button.type = 'button';
                        button.tabIndex = -1;
                        button.textContent = '×';
                        button.title = '記憶を消す';
                        button.setAttribute('aria-label', '記憶を消す');
                        button.addEventListener('mousedown', (event) => event.preventDefault());
                        button.addEventListener('click', (event) => {
                            event.preventDefault();
                            window.ipc.postMessage(JSON.stringify({
                                type: 'forget',
                                index: index,
                                text: candidates[index]
                            }));
                            learned[index] = false;
                            render();
                        });
                        return button;
                    }

                    // 記憶を消した結果を行に添える。消せなかった候補には、×を戻す
                    function finishForget(index, text, note, failed, marks) {
                        if (candidates[index] === text) {
                            if (marks.length === candidates.length) learned = marks;
                            else learned[index] = failed;
                            notes[index] = note;
                            render();
                        }
                    }

                    // 中身の大きさ（body の余白込み）を返し、窓を合わせてもらう
                    function postSize() {
                        // 幅の上限やフォントが変わると、語釈の行数も変わる
                        updateGlossClip();
                        const frame = document.getElementById('frame');
                        const rect = frame.getBoundingClientRect();
                        const body = window.getComputedStyle(document.body);
                        // 語釈の面が出入りする一覧では、出したときの大きさで位置を決めてもらう（画面の端で、
                        // 候補を動かすたびに一覧の位置が動かないように）。測る間だけ出すので、描かれない
                        let reserved = rect;
                        if (glossEnabled && !detail && selection >= 0 && glosses.some(Boolean) && !frame.hasAttribute('data-gloss')) {
                            frame.setAttribute('data-gloss', '');
                            reserved = frame.getBoundingClientRect();
                            frame.removeAttribute('data-gloss');
                        }
                        const outerWidth = (box) => Math.ceil(box.width + parseFloat(body.paddingLeft) + parseFloat(body.paddingRight));
                        const outerHeight = (box) => Math.ceil(box.height + parseFloat(body.paddingTop) + parseFloat(body.paddingBottom));
                        window.ipc.postMessage(JSON.stringify({
                            type: 'resize',
                            width: outerWidth(rect),
                            height: outerHeight(rect),
                            extraWidth: Math.max(0, outerWidth(reserved) - outerWidth(rect)),
                            extraHeight: Math.max(0, outerHeight(reserved) - outerHeight(rect)),
                            panels: glassPanels(),
                            seq: seq
                        }));
                    }

                    function updateCandidates(next, nextLearned, nextGlosses, nextNotes, id) {
                        candidates = next;
                        learned = nextLearned;
                        glosses = nextGlosses;
                        notes = nextNotes;
                        selection = -1;
                        seq = id;
                        render();
                    }

                    function updateSelection(index, wide, id) {
                        seq = id;
                        expanded = wide;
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
                        applyThemeAndFont(appearance);
                        glossEnabled = appearance.gloss !== false;
                        document.documentElement.style.setProperty('--kz-size', appearance.size + 'px');
                        render();
                    }

                    // フォントは使われてから読み込まれるので、読み終えたら測り直す
                    document.fonts.addEventListener('loadingdone', postSize);

                    window.addEventListener('DOMContentLoaded', () => {
                        // 同梱フォントは文字を描くまで読まれず、読み終えるまで文字が出ない。最初の候補の前に読んでおく
                        for (const weight of [400, 700]) {
                            document.fonts.load(weight + ' 14px "IBM Plex Sans JP"', 'あ').catch(() => {});
                        }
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
                <div id="frame">
                    <main>
                        <div id="candidate-list"></div>
                        <footer>
                            <img src="http://kuzukey.localhost/icon.png" alt="" width="16" height="16">
                            <span id="position"></span>
                        </footer>
                    </main>
                    <aside id="gloss"></aside>
                </div>
            </body>
        </html>"##;
