import { useEffect, useRef, useState } from "react";
import { useSearchParams } from "react-router";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { CircleHelp, Download, Mail, Shield } from "lucide-react";
import { Button, buttonVariants } from "@/components/ui/button";
import { Card, LoadState, Section, SettingCard, SettingRow, SwitchRow } from "@/components/page";
import { SupportDialog } from "@/components/support-dialog";
import appIcon from "../../src-tauri/icons/128x128.png";
import { useConfig } from "@/lib/config";
import iconLicense from "../../node_modules/lucide-react/LICENSE?raw";
import license from "../../../LICENSE?raw";

const REPOSITORY = "https://github.com/1llum1n4t1s/KuzuKey";

const COPYRIGHTS = license.split(/\r?\n/).filter((line) => line.startsWith("Copyright"));

type Check =
    | { state: "idle" }
    | { state: "checking" }
    | { state: "latest" }
    | { state: "newer"; version: string; reason?: string }
    | { state: "updating"; version: string }
    | { state: "started" }
    | { state: "failed"; reason: string };

const external = { target: "_blank", rel: "noopener noreferrer" } as const;

function Link({ href, children }: { href: string; children: React.ReactNode }) {
    return (
        <a className="underline underline-offset-2" href={href} {...external}>
            {children}
        </a>
    );
}

let updating: { version: string; done: Promise<unknown> } | null = null;

function Version() {
    const [version, setVersion] = useState("—");
    const [check, setCheck] = useState<Check>({ state: "idle" });
    const [search] = useSearchParams();
    const updated = search.has("updated");

    useEffect(() => {
        getVersion().then(setVersion).catch((error) => console.error("Failed to get the version:", error));
    }, []);

    const busy = check.state === "checking" || check.state === "updating" || check.state === "started";

    const checkButton = useRef<HTMLButtonElement>(null);
    useEffect(() => {
        if (check.state === "started" && document.activeElement === document.body) checkButton.current?.focus();
    }, [check.state]);

    const checkUpdate = async () => {
        if (busy) return;
        setCheck({ state: "checking" });
        try {
            const newer = await invoke<string | null>("check_update");
            setCheck(newer ? { state: "newer", version: newer } : { state: "latest" });
        } catch (error) {
            setCheck({ state: "failed", reason: `確認できませんでした。${error}` });
        }
    };

    const updateNow = async (newer: string) => {
        if (busy) return;
        updating ??= { version: newer, done: invoke("update_now") };
        const { version, done } = updating;
        setCheck({ state: "updating", version });
        try {
            await done.finally(() => {
                if (mounted.current) updating = null;
            });
            setCheck({ state: "started" });
        } catch (error) {
            setCheck({ state: "newer", version, reason: String(error) });
        }
    };

    const mounted = useRef(false);
    useEffect(() => {
        mounted.current = true;
        if (updating) void updateNow(updating.version);
        return () => {
            mounted.current = false;
        };
    }, []);

    return (
        <div className="p-4">
            <div className="flex items-start gap-4">
                <dl className="grid flex-1 grid-cols-[auto_1fr] gap-x-6 gap-y-3 py-1.5 text-sm">
                    <dt className="text-muted-foreground">バージョン</dt>
                    <dd className="tabular-nums select-text">{version}</dd>
                    <dt className="text-muted-foreground">変換モデル</dt>
                    <dd className="select-text">Mitsume v1</dd>
                </dl>
                <Button ref={checkButton} variant="secondary" className="aria-disabled:opacity-50" onClick={checkUpdate} aria-disabled={busy}>
                    {check.state === "checking" ? "確認中…" : "アップデート確認"}
                </Button>
            </div>
            <div role="status" className="text-sm [overflow-wrap:anywhere]">
                {updated && check.state === "idle" && (
                    <p className="mt-3 border-t pt-3">
                        更新しました。更新の前から開いていたアプリは、起動し直すまで前の版のまま動きます。
                    </p>
                )}
                {check.state === "latest" && <p className="mt-3 border-t pt-3">最新の版です。</p>}
                {check.state === "failed" && <p className="mt-3 border-t pt-3 text-destructive">{check.reason}</p>}
                {check.state === "started" && (
                    <p className="mt-3 border-t pt-3">インストールを始めました。この画面はまもなく閉じ、終わると開き直します。</p>
                )}
                {(check.state === "newer" || check.state === "updating") && (
                    <div className="mt-3 space-y-2 border-t pt-3">
                        <p className="font-bold">
                            {check.version === version
                                ? "前の更新が最後まで終わっていません。"
                                : `新しい版 ${check.version} があります。`}
                        </p>
                        {check.state === "newer" && check.reason && (
                            <p className="text-destructive">{check.reason}</p>
                        )}
                        <p className="text-xs text-muted-foreground">
                            {check.state === "updating"
                                ? "インストーラーを取得して確かめています。準備ができると、この画面は閉じます。"
                                : "管理者の許可を確かめる画面で許可すると、取得して入れ替えます。この画面は閉じ、開いているアプリでは、再起動するまで日本語入力がうまく動かないことがあります。"}
                        </p>
                        <Button className="aria-disabled:opacity-50" onClick={() => updateNow(check.version)} aria-disabled={busy}>
                            <Shield aria-hidden />
                            {check.state === "updating" ? "更新中…" : "今すぐ更新"}
                        </Button>
                    </div>
                )}
            </div>
        </div>
    );
}

function Updates() {
    const { config, error, reload, change } = useConfig();
    return (
        <Section title="バージョンと更新プログラム">
            <SettingCard>
                <Version />
                {config && (
                    <SwitchRow
                        icon={<Download />}
                        title="自動アップデート"
                        description="新しい版を自動で確かめて取得し、管理者がサインインした直後に入れ替えます"
                        checked={config.update.auto_update}
                        onCheckedChange={(value) => change("update", { auto_update: value })}
                    />
                )}
            </SettingCard>
            {!config && <LoadState what="設定" error={error} reload={reload} />}
        </Section>
    );
}

export const About = () => {
    return (
        <div className="space-y-6">
            <header className="flex items-center gap-4">
                <img src={appIcon} alt="" className="size-16" />
                <div>
                    <h1 className="text-3xl font-bold text-foreground">KuzuKey</h1>
                    <p className="text-sm text-muted-foreground">Windows 向けの日本語入力システム（IME）</p>
                </div>
            </header>

            <Updates />

            <Section title="サポート">
                <SettingCard>
                    <SettingRow
                        icon={<Mail />}
                        title="お問い合わせ"
                        description="KuzuKey について Kagayoi Support へお問い合わせいただけます"
                    >
                        {() => <SupportDialog />}
                    </SettingRow>
                    <SettingRow
                        icon={<CircleHelp />}
                        title="最新情報と設定の説明"
                        description="KuzuKey のリポジトリで、最新情報と設定の説明を確認できます"
                    >
                        {() => (
                            <div className="flex flex-none flex-col gap-2">
                                <Button asChild variant="secondary">
                                    <a href={REPOSITORY} {...external}>
                                        リポジトリを開く
                                    </a>
                                </Button>
                                <Button asChild variant="secondary">
                                    <a href={`${REPOSITORY}/blob/main/docs/settings.md`} {...external}>
                                        設定の説明を開く
                                    </a>
                                </Button>
                            </div>
                        )}
                    </SettingRow>
                </SettingCard>
            </Section>

            <Section title="コピーライトとライセンス">
                <Card className="space-y-3 p-4">
                    <div className="space-y-1">
                        {COPYRIGHTS.map((line) => (
                            <p key={line} className="text-sm text-muted-foreground">
                                {line.replace("(c)", "©")}
                            </p>
                        ))}
                    </div>
                    <details className="group text-xs text-muted-foreground">
                        <summary className={buttonVariants({ variant: "secondary", className: "cursor-pointer list-none text-foreground" })}>
                            <span className="group-open:hidden">ライセンスを表示</span>
                            <span className="hidden group-open:inline">ライセンスを閉じる</span>
                        </summary>
                        <div className="mt-3 space-y-3">
                            <pre className="font-mono text-[11px] leading-4 whitespace-pre-wrap select-text">{license}</pre>
                            <p>
                                ニューラル変換のモデル: <Link href="https://huggingface.co/sizumita/mitsume-v1-medium">sizumita/mitsume-v1-medium</Link>・
                                <Link href="https://huggingface.co/sizumita/mitsume-v1-nano">mitsume-v1-nano</Link>（
                                <Link href="https://www.apache.org/licenses/LICENSE-2.0">Apache License 2.0</Link>）。辞書の{" "}
                                <Link href="https://github.com/WorksApplications/SudachiDict">SudachiDict</Link>（Apache License 2.0）と Mozc（BSD 3-Clause）から作られています。同梱せず、有効にするとダウンロードします。実行ファイルに含まれる単漢字・記号の表の条文は、インストール先の licenses フォルダーにあります。ku-nlp の{" "}
                                <Link href="https://huggingface.co/ku-nlp/gpt2-small-japanese-char">gpt2-small-japanese-char</Link>（CC BY-SA 4.0）のトークナイザーデータも使っています。
                            </p>
                            <p>
                                言い換え・翻訳のモデル: <Link href="https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF">tencent/Hy-MT3-1.8B-GGUF</Link>（
                                <Link href="https://huggingface.co/tencent/Hy-MT3-1.8B/blob/3e6f986e50bc409f31168973183bf653b236174d/LICENSE.txt">Apache License 2.0</Link>）。同梱せず、言い換えをオンにするとダウンロードします。
                            </p>
                            <p>
                                変換エンジンは <Link href="https://github.com/azooKey/AzooKeyKanaKanjiConverter">AzooKeyKanaKanjiConverter</Link>（MIT）、推論は{" "}
                                <Link href="https://github.com/ggml-org/llama.cpp">llama.cpp</Link>（MIT）を使っています。MIT License の全文はインストール先の NOTICE.md にあります。
                            </p>
                            <p>
                                既定のフォント: <Link href="https://github.com/IBM/plex">IBM Plex Sans JP</Link>（
                                <Link href="https://openfontlicense.org/open-font-license-official-text/">SIL Open Font License 1.1</Link>
                                、Copyright © 2017 IBM Corp.）。ライセンス全文はインストール先の fonts フォルダーの OFL.txt にあります。
                            </p>
                            <p>
                                設定画面のアイコン: <Link href="https://lucide.dev">Lucide</Link>（ISC。Feather 由来の一部は MIT）
                            </p>
                            <pre className="font-mono text-[11px] leading-4 whitespace-pre-wrap select-text">{iconLicense}</pre>
                        </div>
                    </details>
                </Card>
            </Section>
        </div>
    );
};
