import { useEffect } from "react";
import { useLocation, useNavigate } from "react-router";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";

/** 開いている間にページを指定してもう一度起動されたら、そのページへ移る（src-tauri の `show_running_window`）。 */
export function OpenPage() {
    const navigate = useNavigate();
    useEffect(() => {
        // 指定は Rust 側が持つ。受け口の登録前に届いた分もあるので、登録の後と通知のたびに取り出す
        const open = () =>
            invoke<string | null>("initial_page")
                .then((page) => {
                    if (page) {
                        navigate(page);
                    }
                })
                .catch((error) => console.error("Failed to open the requested page:", error));
        const unlisten = listen("open-page", open);
        unlisten
            .then(open)
            .catch((error) => console.error("Failed to watch the page request:", error));
        return () => {
            unlisten.then((stop) => stop()).catch(() => {});
        };
    }, [navigate]);
    return null;
}

/** ページを移ったら、先頭から見せる（前のページのスクロール位置が残るため）。 */
export function ScrollToTop() {
    const { pathname } = useLocation();
    useEffect(() => {
        window.scrollTo(0, 0);
    }, [pathname]);
    return null;
}
