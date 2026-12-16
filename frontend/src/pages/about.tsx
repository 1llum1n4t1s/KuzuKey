import { useEffect, useState } from "react";
import { useSearchParams } from "react-router";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { Shield } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/page";
import { SupportDialog } from "@/components/support-dialog";
import appIcon from "../../src-tauri/icons/128x128.png";
import iconLicense from "@/assets/icons/LICENSE.txt?raw";
import license from "../../../LICENSE?raw";

const REPOSITORY = "https://github.com/1llum1n4t1s/KuzuKey";

const COPYRIGHTS = license.split(/\r?\n/).filter((line) => line.startsWith("Copyright"));

type Check =
    | { state: "idle" }
    | { state: "checking" }
    | { state: "latest" }
    | { state: "newer"; version: string }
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

function VersionCard() {
    const [version, setVersion] = useState("—");
    const [check, setCheck] = useState<Check>({ state: "idle" });
    // 更新の後に、launcher が開き直したとき
    const [search] = useSearchParams();
    const updated = search.has("updated");

    useEffect(() => {
        getVersion().then(setVersion).catch((error) => console.error("Failed to get the version:", error));
    }, []);

    const busy = check.state === "checking" || check.state === "updating" || check.state === "started";

    // ボタンは disabled にしない（キーボードの操作位置が外れるため）。処理中の押し直しはここで無視する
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
        setCheck({ state: "updating", version: newer });
        try {
            await invoke("update_now");
            setCheck({ state: "started" });
        } catch (error) {
            setCheck({ state: "failed", reason: String(error) });
        }
    };

    return (
        <Card asChild className="p-4">
            <section aria-label="バージョン">
                <div className="flex items-start gap-4">
                    <dl className="grid flex-1 grid-cols-[auto_1fr] gap-x-6 gap-y-3 py-1.5 text-sm">
                        <dt className="text-muted-foreground">バージョン</dt>
                        <dd className="tabular-nums select-text">{version}</dd>
                        <dt className="text-muted-foreground">Zenzai モデル</dt>
                        <dd className="select-text">zenz-v3.5-xsmall</dd>
                    </dl>
                    <Button variant="secondary" className="aria-disabled:opacity-50" onClick={checkUpdate} aria-disabled={busy}>
                        {check.state === "checking" ? "確認中…" : "アップデート確認"}
                    </Button>
                </div>
                {/* 読み上げに結果が届くように、欄は常に置く */}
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
                                {/* 今と同じ版が返るのは、前の更新が途中で止まったとき */}
                                {check.version === version
                                    ? "前の更新が最後まで終わっていません。"
                                    : `新しい版 ${check.version} があります。`}
                            </p>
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
            </section>
        </Card>
    );
}

export const About = () => {
    return (
        <div className="space-y-3">
            <header className="flex items-center gap-4 pb-2">
                <img src={appIcon} alt="" className="size-16" />
                <div>
                    <h1 className="text-3xl font-bold text-foreground">KuzuKey</h1>
                    <p className="text-sm text-muted-foreground">Windows 向けの日本語入力システム（IME）</p>
                </div>
            </header>

            <VersionCard />

            <Card asChild className="space-y-3 p-4">
                <section aria-label="お問い合わせ">
                    <p className="text-sm">KuzuKey について Kagayoi Support へお問い合わせいただけます</p>
                    <SupportDialog />
                </section>
            </Card>

            <Card asChild className="space-y-3 p-4">
                <section aria-label="不具合の報告と説明">
                    <p className="text-sm">KuzuKey のリポジトリで、最新情報の確認や不具合の報告ができます</p>
                    <div className="flex flex-wrap gap-2">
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
                </section>
            </Card>

            <Card asChild className="space-y-1 p-4">
                <section>
                    <h2 className="text-sm font-bold">コピーライト</h2>
                    {COPYRIGHTS.map((line) => (
                        <p key={line} className="text-sm text-muted-foreground">
                            {line.replace("(c)", "©")}
                        </p>
                    ))}
                </section>
            </Card>

            <Card asChild className="space-y-3 p-4 text-xs text-muted-foreground">
                <section>
                    <h2 className="text-sm font-bold text-foreground">ライセンス</h2>
                    <pre className="font-mono text-[11px] leading-4 whitespace-pre-wrap select-text">{license}</pre>
                    <p>
                        Zenzai のモデル: <Link href="https://huggingface.co/Miwa-Keita/zenz-v3.5-xsmall-gguf">Miwa-Keita/zenz-v3.5-xsmall-gguf</Link>（
                        <Link href="https://creativecommons.org/licenses/by-sa/4.0/legalcode.ja">CC BY-SA 4.0</Link>）。ku-nlp の{" "}
                        <Link href="https://huggingface.co/ku-nlp/gpt2-small-japanese-char">gpt2-small-japanese-char</Link>（CC BY-SA 4.0）のトークナイザーデータも使っています。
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
                        設定画面のアイコン: <Link href="https://github.com/microsoft/fluentui-system-icons">Fluent UI System Icons</Link>（MIT）
                    </p>
                    <pre className="font-mono text-[11px] leading-4 whitespace-pre-wrap select-text">{iconLicense}</pre>
                </section>
            </Card>
        </div>
    );
};
