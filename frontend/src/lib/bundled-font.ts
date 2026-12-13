import { invoke } from "@tauri-apps/api/core";

/** 同梱フォント。候補ウィンドウと同じ書体を、設定アプリ全体で使う。 */
export const BUNDLED_FAMILY = "IBM Plex Sans JP";

/** このアプリには同梱していないので、インストール先から読む。読めなければ（開発中など）システムのフォントになる。 */
export function loadBundledFont() {
    Promise.all(
        [
            ["IBMPlexSansJP-Regular.woff2", "400"],
            ["IBMPlexSansJP-Bold.woff2", "700"],
        ].map(async ([name, weight]) => {
            const bytes = await invoke<ArrayBuffer>("bundled_font", { name });
            const face = new FontFace(BUNDLED_FAMILY, bytes, { weight });
            await face.load();
            document.fonts.add(face);
        }),
    ).catch(() => {});
}
