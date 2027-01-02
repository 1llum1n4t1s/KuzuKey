import { useEffect } from "react";
import { useLocation, useNavigate } from "react-router";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";

export function OpenPage() {
    const navigate = useNavigate();
    useEffect(() => {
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

export function ScrollToTop() {
    const { pathname } = useLocation();
    useEffect(() => {
        window.scrollTo(0, 0);
    }, [pathname]);
    return null;
}
