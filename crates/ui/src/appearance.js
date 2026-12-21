// フォントと配色を反映する。各ページの setAppearance が使う。
function applyThemeAndFont(appearance) {
    const root = document.documentElement;
    // 自動以外は、base.css・palette.css がその名前の配色にする
    if (appearance.theme && appearance.theme !== 'auto') {
        root.setAttribute('data-theme', appearance.theme);
    } else {
        root.removeAttribute('data-theme');
    }
    const family = String(appearance.family || '').replace(/["\\]/g, '');
    const list = (family ? '"' + family + '", ' : '') +
        '"IBM Plex Sans JP", "Yu Gothic UI", "Meiryo UI", sans-serif';
    root.style.setProperty('--kz-font', list);
    root.style.setProperty('--kz-weight', appearance.bold ? '700' : '400');
}
