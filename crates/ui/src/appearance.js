function applyThemeAndFont(appearance) {
    const root = document.documentElement;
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
    root.toggleAttribute('data-glass', appearance.glass === true);
}
function glassPanels() {
    if (!document.documentElement.hasAttribute('data-glass')) return [];
    return [...document.querySelectorAll('main, #gloss')]
        .map((element) => ({ rect: element.getBoundingClientRect(), style: getComputedStyle(element) }))
        .filter(({ rect }) => rect.width > 0 && rect.height > 0)
        .map(({ rect, style }) => ({
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
            radii: ['TopLeft', 'TopRight', 'BottomRight', 'BottomLeft']
                .map((corner) => parseFloat(style['border' + corner + 'Radius']) || 0),
        }));
}
