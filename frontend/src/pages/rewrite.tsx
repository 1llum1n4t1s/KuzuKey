import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Command, Globe, TextSelect, WandSparkles } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { OptionSelect } from "@/components/option-select";
import { LoadState, Page, Section, SettingCard, SettingRow, SubRow, SwitchRow } from "@/components/page";
import { useConfig } from "@/lib/config";

const LICENSE_URL =
    "https://huggingface.co/tencent/Hy-MT3-1.8B/blob/3e6f986e50bc409f31168973183bf653b236174d/LICENSE.txt";

// src-tauri/src/ipc.rs の RewriteStatus
type Status = {
    state: "off" | "unsupported" | "downloading" | "verifying" | "ready" | "failed" | "outdated" | "unreachable";
    received: number;
    total: number;
    error: "network" | "disk_full" | "corrupt" | "storage" | null;
};

const FAILURES = {
    network: "ダウンロードできませんでした。インターネットの接続を確かめてください。しばらくすると自動でやり直します。続くときは「もう一度ダウンロード」を押してください",
    disk_full: "空き容量が足りないため、ダウンロードできませんでした。空きを作ってから、もう一度お試しください",
    corrupt: "ダウンロードしたファイルが壊れていました",
    storage: "モデルを保存できませんでした。%LOCALAPPDATA%\\KuzuKey\\models に書き込めるか確かめてください",
};

// crates/server/src/settings.rs の translate_to と同じ値
const LANGUAGES = [
    { value: "english", label: "英語" },
    { value: "chinese", label: "中国語（簡体字）" },
    { value: "korean", label: "韓国語" },
];

const POLL_MS = 1000;

const megabytes = (bytes: number) => Math.round(bytes / 1_000_000).toLocaleString("ja-JP");

/** 画面に出す状態の文。`enable` は設定のスイッチ。 */
function describe(status: Status | null, enable: boolean) {
    if (status === null) return "状態を確認中…";
    switch (status.state) {
        case "unsupported":
            return "この PC の CPU は言い換えに必要な命令（AVX2 など）に対応していないため、使えません";
        case "outdated":
            return "変換サーバーが古いため、まだ使えません。Windows にサインインし直すと使えます";
        case "unreachable":
            return "変換サーバーにつながりません。Windows にサインインし直してください";
        // オンにした直後は、server が設定を読み直すまでオフと答える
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
function useRewriteStatus() {
    const [status, setStatus] = useState<Status | null>(null);
    // 後から出した問い合わせより古い応答は捨てる
    const latest = useRef(0);

    const ask = useCallback(async (retry: boolean) => {
        const ticket = ++latest.current;
        try {
            const next = await invoke<Status>("rewrite_status", { retry });
            if (ticket === latest.current) setStatus(next);
        } catch (error) {
            console.error("Failed to get the rewrite status:", error);
        }
    }, []);

    useEffect(() => {
        let timer: number | undefined;
        let stopped = false;
        // 応答が遅いときに重ならないように、返ってから次を予約する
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

const REWRITE_KEYS = [
    { value: "ctrl-henkan", label: "Ctrl + 変換" },
    { value: "ctrl-shift-space", label: "Ctrl + Shift + Space" },
    { value: "none", label: "なし" },
];

/** 文章の言い換えと翻訳。オンにすると server がモデルをダウンロードする。 */
export const Rewrite = () => {
    const { config, error, reload, change } = useConfig();
    const { status, retry } = useRewriteStatus();
    const failed = status?.state === "failed";
    const enableSwitch = useRef<HTMLButtonElement>(null);
    const retried = useRef(false);
    // 「もう一度ダウンロード」は失敗の状態でなくなると消えるので、スイッチへ移る
    useLayoutEffect(() => {
        if (failed || !retried.current) return;
        retried.current = false;
        if (document.activeElement === document.body) enableSwitch.current?.focus();
    }, [failed]);

    if (!config) {
        return (
            <Page>
                <LoadState what="設定" error={error} reload={reload} />
            </Page>
        );
    }

    const enable = config.rewrite.enable;
    const downloading = status?.state === "downloading" && status.total > 0;

    return (
        <Page>
            <Section title="AI モデル">
                <SettingCard>
                    <SettingRow
                        icon={<WandSparkles />}
                        title="言い換えと翻訳を使う"
                        description="選択した文章の誤字を直して整えたり、丁寧・くだけた・短い言い方に直したり、外国語や日本語に翻訳したりします。この PC の中で処理し、文章を外部に送りません"
                    >
                        {(label) => (
                            <Switch
                                {...label}
                                ref={enableSwitch}
                                checked={enable}
                                // 使えなくなった場合も、オフにはできる。オフにした後のフォーカスを失わないように disabled は使わない
                                className="aria-disabled:cursor-not-allowed aria-disabled:opacity-50"
                                aria-disabled={status?.state === "unsupported" && !enable}
                                onCheckedChange={(value) => {
                                    if (value && status?.state === "unsupported") return;
                                    change("rewrite", { enable: value });
                                }}
                            />
                        )}
                    </SettingRow>
                    <SubRow className="space-y-1 text-xs text-muted-foreground">
                        <p>
                            オンにするとモデル（Hy-MT3-1.8B、約 1.35
                            GB）をダウンロードします。オフにしても、取得済みのモデルは残ります。使っている間はメモリを約 2.1 GB
                            使います
                        </p>
                        <p>意味が変わることがあります。選ぶ前に確かめてください</p>
                    </SubRow>
                    <SubRow className="space-y-2 text-xs">
                        {/* 進み具合は毎秒変わるので、読み上げるのは状態の文だけにする */}
                        <p role="status" className={failed ? "text-destructive" : undefined}>
                            {describe(status, enable)}
                        </p>
                        {downloading && (
                            <div className="flex items-center gap-3">
                                <progress
                                    aria-label="モデルのダウンロード"
                                    className="h-2 flex-1 accent-primary"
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
                    <SubRow className="flex flex-wrap items-center justify-between gap-3 text-xs text-muted-foreground">
                        <p>モデルのライセンスは Apache License 2.0 です</p>
                        <Button asChild variant="secondary" size="sm">
                            <a href={LICENSE_URL} target="_blank" rel="noopener noreferrer">
                                条文を開く
                            </a>
                        </Button>
                    </SubRow>
                </SettingCard>
            </Section>
            <Section title="始め方と翻訳先">
                <SettingCard>
                    <SwitchRow
                        icon={<TextSelect />}
                        title="選択した文章の上にボタンを出す"
                        description={
                            "文章を範囲選択すると、すぐ上に「言い換え・翻訳」ボタンを出します。オフにしても、キーで始められます" +
                            (enable ? "" : "。言い換えと翻訳を使うと切り替えられます")
                        }
                        checked={config.rewrite.selection_button}
                        disabled={!enable}
                        onCheckedChange={(value) =>
                            change("rewrite", { selection_button: value })
                        }
                    />
                    <SettingRow
                        icon={<Command />}
                        title="始めるキー"
                        description={
                            "文章を選択して押すと、言い換えと翻訳を始めます。変換キーの無いキーボードでは Ctrl + Shift + Space を選びます" +
                            (enable ? "" : "。言い換えと翻訳を使うと切り替えられます")
                        }
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                disabled={!enable}
                                value={config.keys.rewrite}
                                options={REWRITE_KEYS}
                                onValueChange={(rewrite) => change("keys", { rewrite })}
                            />
                        )}
                    </SettingRow>
                    <SettingRow
                        icon={<Globe />}
                        title="翻訳先の言語"
                        description={
                            "日本語の文章を、選んだ言語に翻訳します。日本語を含まない文章は、日本語に翻訳します" +
                            (enable ? "" : "。言い換えと翻訳を使うと切り替えられます")
                        }
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                disabled={!enable}
                                // 知らない値は、server も英語とみなす
                                value={
                                    LANGUAGES.some(({ value }) => value === config.rewrite.translate_to)
                                        ? config.rewrite.translate_to
                                        : "english"
                                }
                                options={LANGUAGES}
                                onValueChange={(value) =>
                                    change("rewrite", { translate_to: value })
                                }
                            />
                        )}
                    </SettingRow>
                </SettingCard>
            </Section>
        </Page>
    );
};
