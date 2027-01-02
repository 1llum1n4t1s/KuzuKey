import { useEffect, useRef } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { toast } from "sonner";
import { enqueue, failedSaveCount } from "@/lib/config";

const CLOSE_TIMEOUT_MS = 5000;

const flushers = new Set<() => void>();

export function useFlushOnClose(flush: () => void) {
    const latest = useRef(flush);
    latest.current = flush;
    useEffect(() => {
        const run = () => latest.current();
        flushers.add(run);
        return () => {
            flushers.delete(run);
        };
    }, []);
}

async function flush() {
    const failedBefore = failedSaveCount();
    flushers.forEach((run) => run());
    let timer: number | undefined;
    const finished = await Promise.race([
        enqueue(async () => true),
        new Promise<boolean>((resolve) => {
            timer = window.setTimeout(() => resolve(false), CLOSE_TIMEOUT_MS);
        }),
    ]);
    window.clearTimeout(timer);
    return finished && failedSaveCount() === failedBefore;
}

export function watchClose() {
    let warned = false;
    getCurrentWindow()
        .onCloseRequested(async (event) => {
            const saved = await flush().catch(() => false);
            if (saved || warned) return;
            warned = true;
            event.preventDefault();
            toast("保存できていない変更があります", {
                description: "もう一度閉じると、保存できなくても閉じます。",
                duration: 10000,
            });
        })
        .catch((error) => console.error("Failed to watch the close request:", error));
}
