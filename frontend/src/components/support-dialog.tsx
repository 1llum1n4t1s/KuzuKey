import { useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogTitle, DialogTrigger } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { Switch } from "@/components/ui/switch";
import { OptionSelect } from "@/components/option-select";
import { Card } from "@/components/page";

const PORTAL = "https://support.kagayoi.com";

const CATEGORIES = [
    { value: "bug", label: "不具合" },
    { value: "question", label: "使い方・質問" },
    { value: "feature", label: "機能の要望" },
    { value: "billing", label: "購入・課金" },
    { value: "other", label: "その他" },
];

function Field({ id, label, children }: { id: string; label: string; children: React.ReactNode }) {
    return (
        <div className="space-y-1.5">
            <label htmlFor={id} className="block text-sm font-medium">
                {label}
            </label>
            {children}
        </div>
    );
}

// 開くたびに作り直す（SupportDialog の key）ので、閉じると入力は残らない
function SupportForm({ onClose }: { onClose: () => void }) {
    const [name, setName] = useState("");
    const [email, setEmail] = useState("");
    const [category, setCategory] = useState("question");
    const [content, setContent] = useState("");
    const [code, setCode] = useState("");
    // 添付するログ。null は添付しない
    const [logs, setLogs] = useState<string | null>(null);
    const [preview, setPreview] = useState(false);
    // input: 入力中、code: 確認コード待ち、done: 受付済み
    const [step, setStep] = useState<"input" | "code" | "done">("input");
    const [busy, setBusy] = useState(false);
    const [result, setResult] = useState<{ text: string; failed: boolean } | null>(null);
    const done = step === "done";
    const locked = busy || done;

    const emailInput = useRef<HTMLInputElement>(null);
    const closeButton = useRef<HTMLButtonElement>(null);
    const codeInput = useRef<HTMLInputElement>(null);
    // 確認コードを頼んだときのフォーカスの位置
    const requestedFrom = useRef<Element | null>(null);
    // 応答の後に移すのは、利用者が別の場所へ移っていないときだけ。消えた要素のフォーカスは FocusScope が
    // ダイアログ本体へ移すので、その前（layout effect）で確かめる
    useLayoutEffect(() => {
        const focused = document.activeElement;
        // 受け付けると送信ボタンと確認コードの欄は消え、種別とログのスイッチは使えなくなる
        const lost = focused === document.body || !!focused?.matches(":disabled");
        if (step === "done" && lost) closeButton.current?.focus();
        else if (step === "code" && (lost || focused === requestedFrom.current)) codeInput.current?.focus();
    }, [step]);

    // ボタンは disabled にしない（キーボードの操作位置が外れるため）。処理中の押し直しはここで無視する
    const run = async (progress: string, action: () => Promise<string>) => {
        if (busy) return;
        setBusy(true);
        setResult({ text: progress, failed: false });
        try {
            setResult({ text: await action(), failed: false });
        } catch (error) {
            setResult({ text: String(error), failed: true });
        } finally {
            setBusy(false);
        }
    };

    const attachLogs = (attach: boolean) => {
        if (busy) return;
        if (!attach) {
            setLogs(null);
            setPreview(false);
            setResult(null);
            return;
        }
        run("ログを読み込んでいます…", async () => {
            const text = await invoke<string>("read_support_logs");
            if (!text) throw "添付できるログがまだありません。";
            setLogs(text);
            return "ログを添付します。";
        });
    };

    const requestCode = () =>
        run("送信しています…", async () => {
            requestedFrom.current = document.activeElement;
            await invoke("request_support_code", { email });
            setCode("");
            setStep("code");
            return "確認コードをメールで送信しました。";
        });

    const submit = () =>
        run("送信しています…", async () => {
            const reference = await invoke<string>("submit_support_inquiry", {
                // 日本語入力のままで打った全角の数字も受け付ける
                code: code.normalize("NFKC").trim(),
                inquiry: { name, category, content, logs },
            });
            setStep("done");
            return `お問い合わせを ${reference} として受け付けました。`;
        });

    return (
        <DialogContent
            // 書きかけを消さないように、外を押しても閉じない
            onInteractOutside={(event) => event.preventDefault()}
            // 変換を取り消す Esc、送信中の Esc、内容を書きかけのときの Esc では閉じない
            onEscapeKeyDown={(event) => {
                if (busy || (content && !done) || event.isComposing || event.keyCode === 229) event.preventDefault();
            }}
        >
            <form
                className="flex min-h-0 flex-col gap-3"
                onSubmit={(event) => {
                    event.preventDefault();
                    if (step === "input") requestCode();
                    else if (step === "code") submit();
                }}
            >
                {/* 窓が小さいときは欄だけを送る。結果と操作は下に残し、欄に重ねない（重ねると確認コードの欄が隠れる） */}
                <div className="-mx-1 min-h-0 space-y-3 overflow-y-auto overscroll-contain px-1 py-0.5">
                    <div className="space-y-1.5">
                        <DialogTitle>お問い合わせ</DialogTitle>
                        <DialogDescription>
                            KuzuKey についてのご質問や不具合をご連絡ください。送信前にメールで本人確認します。入力した内容と、KuzuKey と Windows
                            の版（選んだ場合はログも）を Kagayoi Support へ送ります。
                        </DialogDescription>
                    </div>

                    <div className="grid grid-cols-2 gap-3">
                        <Field id="support-name" label="お名前（任意）">
                            <Input
                                id="support-name"
                                name="name"
                                autoComplete="name"
                                maxLength={100}
                                value={name}
                                readOnly={locked}
                                onChange={(event) => setName(event.target.value)}
                            />
                        </Field>
                        <Field id="support-email" label="メールアドレス（必須）">
                            <Input
                                ref={emailInput}
                                id="support-email"
                                name="email"
                                type="email"
                                autoComplete="email"
                                maxLength={254}
                                required
                                value={email}
                                readOnly={locked || step === "code"}
                                onChange={(event) => setEmail(event.target.value)}
                            />
                        </Field>
                    </div>

                    <Field id="support-category" label="お問い合わせ種別（必須）">
                        <OptionSelect
                            id="support-category"
                            className="w-full"
                            value={category}
                            onValueChange={setCategory}
                            options={CATEGORIES}
                            disabled={done}
                        />
                    </Field>

                    <Field id="support-content" label="内容（必須）">
                        <Textarea
                            id="support-content"
                            name="content"
                            className="max-h-40 min-h-24"
                            maxLength={10000}
                            required
                            value={content}
                            readOnly={locked}
                            onChange={(event) => setContent(event.target.value)}
                        />
                    </Field>

                    <div className="space-y-2">
                        <div className="flex items-center justify-between gap-2">
                            <label htmlFor="support-logs" className="text-sm font-medium">
                                ログを添付する
                            </label>
                            <Switch id="support-logs" checked={logs !== null} onCheckedChange={attachLogs} disabled={done} />
                        </div>
                        <p className="text-muted-foreground text-xs">
                            不具合の調査に使う KuzuKey の動作の記録です。入力した文字や変換候補は書かない仕組みで、送る前に内容を確認できます。
                        </p>
                        {logs !== null && (
                            <>
                                <Button type="button" variant="secondary" size="sm" aria-expanded={preview} onClick={() => setPreview(!preview)}>
                                    {preview ? "添付する内容を閉じる" : "添付する内容を確認"}
                                </Button>
                                {preview && (
                                    <pre tabIndex={0} aria-label="添付するログ" className="bg-muted max-h-32 overflow-auto rounded-md p-2 text-xs select-text">
                                        {logs}
                                    </pre>
                                )}
                            </>
                        )}
                    </div>

                    {step === "code" && (
                        <Card className="space-y-2 p-3">
                            <Field id="support-code" label="確認コード（6 桁）">
                                <div className="flex flex-wrap gap-2">
                                    <Input
                                        ref={codeInput}
                                        id="support-code"
                                        name="code"
                                        className="w-32"
                                        inputMode="numeric"
                                        autoComplete="one-time-code"
                                        required
                                        value={code}
                                        readOnly={busy}
                                        onChange={(event) => setCode(event.target.value)}
                                    />
                                    <Button type="button" variant="secondary" className="aria-disabled:opacity-50" aria-disabled={busy} onClick={requestCode}>
                                        コードを再送
                                    </Button>
                                    <Button
                                        type="button"
                                        variant="secondary"
                                        className="aria-disabled:opacity-50"
                                        aria-disabled={busy}
                                        onClick={() => {
                                            if (busy) return;
                                            // このボタンは確認コードの欄ごと消える
                                            emailInput.current?.focus();
                                            setStep("input");
                                            setResult(null);
                                        }}
                                    >
                                        メールアドレスを変更
                                    </Button>
                                </div>
                            </Field>
                        </Card>
                    )}
                </div>

                <div className="space-y-2">
                    {/* 読み上げに結果が届くように、欄は常に置く */}
                    <div role="status" className="text-sm select-text [overflow-wrap:anywhere]">
                        {result && <p className={result.failed ? "text-destructive" : undefined}>{result.text}</p>}
                    </div>

                    <div className="flex flex-wrap items-center justify-between gap-2">
                        <Button asChild variant="outline">
                            <a href={PORTAL} target="_blank" rel="noopener noreferrer">
                                お問い合わせ状況を確認
                            </a>
                        </Button>
                        <div className="flex gap-2">
                            <Button
                                ref={closeButton}
                                type="button"
                                variant="secondary"
                                className="aria-disabled:opacity-50"
                                aria-disabled={busy}
                                onClick={() => !busy && onClose()}
                            >
                                {done ? "閉じる" : "キャンセル"}
                            </Button>
                            {!done && (
                                <Button type="submit" className="aria-disabled:opacity-50" aria-disabled={busy}>
                                    {step === "code" ? "認証して送信" : "お問い合わせを送信"}
                                </Button>
                            )}
                        </div>
                    </div>
                </div>
            </form>
        </DialogContent>
    );
}

export function SupportDialog() {
    const [open, setOpen] = useState(false);
    // 閉じた後にボタンへ操作位置が戻るように、フォームは閉じるときではなく開くときに作り直す
    const [opened, setOpened] = useState(0);
    return (
        <Dialog
            open={open}
            onOpenChange={(next) => {
                if (next) setOpened((count) => count + 1);
                setOpen(next);
            }}
        >
            <DialogTrigger asChild>
                <Button variant="secondary">お問い合わせフォームを開く</Button>
            </DialogTrigger>
            <SupportForm key={opened} onClose={() => setOpen(false)} />
        </Dialog>
    );
}
