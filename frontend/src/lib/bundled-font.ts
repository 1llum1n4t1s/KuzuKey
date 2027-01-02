import { invoke } from "@tauri-apps/api/core";

export const BUNDLED_FAMILY = "IBM Plex Sans JP";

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
