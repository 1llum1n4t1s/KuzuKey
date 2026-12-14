import { useEffect } from "react";
import { useNavigate } from "react-router";
import { listen } from "@tauri-apps/api/event";

/** 開いている間にページを指定してもう一度起動されたら、そのページへ移る（src-tauri の `show_running_window`）。 */
export function OpenPage() {
    const navigate = useNavigate();
    useEffect(() => {
        const unlisten = listen<string>("open-page", (event) => navigate(event.payload));
        unlisten.catch((error) => console.error("Failed to watch the page request:", error));
        return () => {
            unlisten.then((stop) => stop()).catch(() => {});
        };
    }, [navigate]);
    return null;
}
