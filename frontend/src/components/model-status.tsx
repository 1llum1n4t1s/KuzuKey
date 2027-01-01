import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { SubRow } from "@/components/page";

export type ModelState = {
    state: "off" | "unsupported" | "downloading" | "verifying" | "ready" | "failed" | "outdated" | "unreachable";
    received: number;
    total: number;
    error: "network" | "disk_full" | "corrupt" | "storage" | "load" | null;
};

const FAILURES = {
    network: "ダウンロードできませんでした。インターネットの接続を確かめてください。しばらくすると自動でやり直します。続くときは「もう一度ダウンロード」を押してください",
    disk_full: "空き容量が足りないため、ダウンロードできませんでした。空きを作ってから、もう一度お試しください",
    corrupt: "ダウンロードしたファイルが壊れていました",
    storage: "モデルを保存できませんでした。%LOCALAPPDATA%\\KuzuKey\\models に書き込めるか確かめてください",
    load: "モデルを読み込めませんでした。ほかのアプリを閉じてメモリを空けてから、「もう一度ダウンロード」を押してください。モデルを確かめて、壊れていれば取り直します",
};

const POLL_MS = 1000;

const megabytes = (bytes: number) => Math.round(bytes / 1_000_000).toLocaleString("ja-JP");

/** 画面に出す状態の文。`enable` は設定のスイッチ、`feature` は「この PC の CPU は」に続く機能の名前。 */
function describe(status: ModelState | null, enable: boolean, feature: string) {
    if (status === null) return "状態を確認中…";
    switch (status.state) {
        case "unsupported":
            return `この PC の CPU は${feature}に必要な命令（AVX2 など）に対応していないため、使えません`;
        case "outdated":
            return "変換サーバーが古いため、まだ使えません。Windows にサインインし直すと使えます";
        case "unreachable":
            return "変換サーバーにつながりません。Windows にサインインし直してください";
        case "off":
            return enable ? "準備中…" : "オフ";
        case "downloading":
            return "モデルをダウンロード中";
        case "verifying":
            return "ダウンロードしたモデルを確認中…";
        case "ready":
            return "利用可能";
        case "failed":
            return status.error ? FAILURES[status.error] : "ダウンロードできませんでした";
    }
}

/** 表示している間、モデルの状態を時々尋ねる。`retry` は失敗した取得をやり直す。 */
export function useModelStatus(command: "rewrite_status" | "neural_model_status") {
    const [status, setStatus] = useState<ModelState | null>(null);
    const latest = useRef(0);

    const ask = useCallback(
        async (retry: boolean) => {
            const ticket = ++latest.current;
            try {
                const next = await invoke<ModelState>(command, { retry });
                if (ticket === latest.current) setStatus(next);
            } catch (error) {
                console.error("Failed to get the model status:", error);
            }
        },
        [command],
    );

    useEffect(() => {
        let timer: number | undefined;
        let stopped = false;
        const poll = async () => {
            if (!document.hidden) await ask(false);
            if (!stopped) timer = window.setTimeout(poll, POLL_MS);
        };
        poll();
        return () => {
            stopped = true;
            window.clearTimeout(timer);
        };
    }, [ask]);

    return { status, retry: () => ask(true) };
}

/** モデルの状態の文と、ダウンロードの進み具合、やり直すボタン。ボタンが消えるとき、フォーカスを `focus` に移す。 */
export function ModelStatus({
    status,
    retry,
    enable,
    feature,
    focus,
}: {
    status: ModelState | null;
    retry: () => Promise<void>;
    enable: boolean;
    feature: string;
    focus: React.RefObject<HTMLButtonElement | null>;
}) {
    const failed = status?.state === "failed";
    const downloading = status?.state === "downloading" && status.total > 0;
    const retried = useRef(false);
    useLayoutEffect(() => {
        if (failed || !retried.current) return;
        retried.current = false;
        if (document.activeElement === document.body) focus.current?.focus();
    }, [failed, focus]);

    return (
        <SubRow className="space-y-2 text-xs">
            <p role="status" className={failed ? "text-destructive" : undefined}>
                {describe(status, enable, feature)}
            </p>
            {downloading && (
                <div className="flex items-center gap-3">
                    <progress
                        aria-label="モデルのダウンロード"
                        className="h-2 flex-1 appearance-none overflow-hidden rounded-full bg-muted [&::-webkit-progress-bar]:bg-muted [&::-webkit-progress-value]:bg-primary forced-colors:appearance-auto"
                        max={status.total}
                        value={status.received}
                    />
                    <span className="tabular-nums text-muted-foreground">
                        {Math.floor((status.received / status.total) * 100)}%（{megabytes(status.received)} /{" "}
                        {megabytes(status.total)} MB）
                    </span>
                </div>
            )}
            {failed && (
                <Button
                    size="sm"
                    onClick={() => {
                        retried.current = true;
                        void retry();
                    }}
                >
                    もう一度ダウンロード
                </Button>
            )}
        </SubRow>
    );
}
