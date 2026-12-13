// 窓を閉じる（× ボタン・Alt+F4）前に、まだ保存していない入力を保存する
import { useEffect, useRef } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { toast } from "sonner";
import { enqueue, failedSaveCount } from "@/lib/config";

/** 保存を待つ時間の上限。応答が無くても、窓は閉じられる */
const CLOSE_TIMEOUT_MS = 5000;

const flushers = new Set<() => void>();

/** 入力が止まってから・欄を離れてから保存する画面は、保留中の保存を始める関数を登録する。 */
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

/** 保留中の保存を始めて、順番待ちの保存が終わるのを待つ。すべて保存できたら true。 */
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

/** 起動時に 1 回呼ぶ。閉じる要求は、`preventDefault` しなければ、処理の後に窓が破棄される。 */
export function watchClose() {
    // 保存できないときに閉じるのを止めるのは 1 回だけにして、閉じられなくならないようにする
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
