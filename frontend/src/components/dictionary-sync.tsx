import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Cloud, Folder, type LucideIcon } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Card, LoadState, Section, SettingCard, SettingRow } from "@/components/page";
import { describeError, enqueue, type AppConfig } from "@/lib/config";

type SyncConfig = AppConfig["dictionary_sync"];

const NOT_CONFIGURED: SyncConfig = { enable: false, folder: "", drive_account: "", drive_connection: "" };

// server が書く同期の状態（crates/user-dictionary-sync の status）。語・コメント・パスは入らない
type SyncStatus = {
    checked_at: number;
    last_success_at: number;
    devices: number;
    error: string | null;
    newer_version: boolean;
    future_stamp: boolean;
};

/** 同期先の 1 つ。 */
type Destination = {
    id: string;
    icon: LucideIcon;
    title: string;
    /** 選ぶ手がかり。説明の上に目立たせて出す */
    recommendation?: string;
    description: string;
    /** 使っている（止めている間も含む）ときの、アカウントやフォルダー。使っていなければ null */
    current: string | null;
    /** このビルドで選べるか */
    available: boolean;
    /** 使っているときのボタン */
    changeLabel: string;
    connect: () => void;
    /** ログインを待っている間の案内と取り消し */
    waiting: { message: string; cancel: () => void } | null;
};

// エラーの種別ごとの、決まった文。語やフォルダーの名前は入れない
const ERRORS: Record<string, string> = {
    folder_missing: "同期のフォルダーが見つかりません。フォルダーを元の場所に戻すか、フォルダーを変更してください",
    folder_invalid: "選んだフォルダーは同期に使えません。フォルダーを変更してください",
    folder_unavailable: "同期のフォルダーの中を調べられませんでした",
    publish_failed: "同期のフォルダーに書き込めませんでした",
    lock_timeout: "ほかの処理がユーザー辞書を使っているため、同期できませんでした。しばらくしてから、もう一度お試しください",
    dictionary_unreadable: "この PC のユーザー辞書のファイルを読めませんでした",
    record_newer: "新しい版の KuzuKey が作った同期の記録があります。KuzuKey を更新してください",
    sign_in_required: "Google ドライブを使う許可が切れました。もう一度ログインしてください。",
    drive_unavailable: "Google ドライブにつながりませんでした。通信の状態を確かめて、もう一度同期してください。",
    storage_full: "Google ドライブの空き容量が足りません。空き容量を増やしてから、もう一度同期してください。",
    too_large: "ユーザー辞書が大きすぎて同期できません。単語かコメントを減らしてください。",
};
const OTHER_ERROR = "同期できませんでした";

const POLL_MS = 5000;
const SIGN_IN_POLL_MS = 1000;

const formatTime = (millis: number) => new Date(millis).toLocaleString("ja-JP");

/** ユーザー辞書ページの「ほかの PC との同期」。同じ Google アカウントかフォルダーを選んだ端末と語がそろう。 */
export function DictionarySync({ onSynced }: { onSynced: () => void }) {
    const [sync, setSync] = useState<SyncConfig | null>(null);
    const [status, setStatus] = useState<SyncStatus | null>(null);
    const [busy, setBusy] = useState(false);
    // ログインの途中か。画面を開き直しても分かるように、Rust 側に尋ねる
    const [signingIn, setSigningIn] = useState(false);
    // このビルドで Google ドライブを使えるか。使えなければ、ログインのボタンを出さない
    const [driveAvailable, setDriveAvailable] = useState(false);
    const [loadError, setLoadError] = useState<string | null>(null);
    // 同期の状態が更新されたとき（今すぐ同期、別の PC の変更を取り込んだ定期の同期）に、一覧を読み直してもらう
    const onSyncedRef = useRef(onSynced);
    onSyncedRef.current = onSynced;
    const checkedAt = useRef<number | null>(null);

    // 読めないときは「未設定」にしない（同期中でも、始める操作を出してしまうため）。読めていた値は残す
    const loadConfig = useCallback(() => {
        setLoadError(null);
        enqueue(() => invoke<AppConfig>("get_config"))
            .then((config) => setSync(config.dictionary_sync ?? NOT_CONFIGURED))
            .catch((error) => setLoadError(describeError(error)));
    }, []);

    const loadStatus = useCallback(() => {
        invoke<SyncStatus | null>("get_dictionary_sync_status")
            .then((next) => {
                setStatus(next);
                // 最初の読み込みでは読み直さない（ページが今読んだところ）。同期が 1 回進んだら読み直す
                const at = next?.checked_at ?? 0;
                if (checkedAt.current !== null && at !== checkedAt.current) onSyncedRef.current();
                checkedAt.current = at;
            })
            .catch(() => setStatus(null));
    }, []);

    const loadSigningIn = useCallback(() => {
        invoke<boolean>("google_drive_signing_in")
            .then(setSigningIn)
            .catch(() => setSigningIn(false));
    }, []);

    useEffect(() => {
        loadConfig();
        loadStatus();
        loadSigningIn();
        invoke<boolean>("google_drive_available")
            .then(setDriveAvailable)
            .catch(() => setDriveAvailable(false));
    }, [loadConfig, loadStatus, loadSigningIn]);

    // 開き直した画面でも、ログインが終わったら結果を読み直す
    useEffect(() => {
        if (!signingIn) return;
        const timer = window.setInterval(loadSigningIn, SIGN_IN_POLL_MS);
        return () => {
            window.clearInterval(timer);
            loadConfig();
            loadStatus();
        };
    }, [signingIn, loadSigningIn, loadConfig, loadStatus]);

    // 同期が動いている間は、状態を時々読み直す
    useEffect(() => {
        if (!sync?.enable) return;
        const timer = window.setInterval(loadStatus, POLL_MS);
        return () => window.clearInterval(timer);
    }, [sync?.enable, loadStatus]);

    // アカウントの名前が取れていなければ、同期に成功した後で取り直す
    const unnamed = !!sync?.drive_connection && sync.drive_account === "";
    const syncedAt = status && !status.error ? status.last_success_at : 0;
    useEffect(() => {
        if (!unnamed || syncedAt === 0) return;
        enqueue(() => invoke<boolean>("refresh_google_drive_account"))
            .then((saved) => saved && loadConfig())
            .catch(() => {});
    }, [unnamed, syncedAt, loadConfig]);

    const primaryRef = useRef<HTMLButtonElement>(null);
    const destinationsRef = useRef<HTMLDivElement>(null);
    const stopped = useRef(false);
    // 停止で「同期を止める」が消えた後は、「同期を再開」へ、それも無ければ同期先の欄へフォーカスを移す
    useEffect(() => {
        if (!stopped.current || sync?.enable) return;
        stopped.current = false;
        if (document.activeElement === document.body) (primaryRef.current ?? destinationsRef.current)?.focus();
    }, [sync]);

    // 操作は 1 つずつ行う。失敗は理由を出して、状態を読み直す
    const act = async (task: () => Promise<unknown>, failure: string) => {
        setBusy(true);
        try {
            await enqueue(task);
        } catch (error) {
            toast(failure, { description: describeError(error) });
        } finally {
            setBusy(false);
            loadConfig();
            loadStatus();
            loadSigningIn();
        }
    };

    const choose = () =>
        act(async () => {
            const folder = await invoke<string | null>("choose_dictionary_sync_folder");
            if (folder) toast("同期を始めました");
        }, "同期を始められませんでした");

    const resume = () => act(() => invoke("resume_dictionary_sync"), "同期を再開できませんでした");

    const stop = () =>
        act(async () => {
            const cleaned = await invoke<boolean>("stop_dictionary_sync");
            stopped.current = true;
            toast("同期を止めました", {
                description: cleaned
                    ? undefined
                    : "この PC に残した許可と辞書の写しを消せませんでした。設定アプリの次の起動で消します。",
            });
        }, "同期を止められませんでした");

    // ブラウザーでのログインを最大 5 分待つので、ほかの設定の保存を止める enqueue の外で呼ぶ。
    // 待つ間もほかの操作はでき、操作するとこのログインの結果は捨てられる
    const signIn = async () => {
        setSigningIn(true);
        try {
            if (await invoke<boolean>("connect_google_drive")) toast("同期を始めました");
        } catch (error) {
            toast("同期を始められませんでした", { description: describeError(error) });
        } finally {
            loadSigningIn();
            loadConfig();
            loadStatus();
        }
    };

    const cancelSignIn = () => void invoke("cancel_google_drive_sign_in").then(loadSigningIn);

    // 同期の完了を最大 30 秒待つので、ほかの操作を止める enqueue の外で呼ぶ（待つ間は busy で操作を止める）
    const now = async () => {
        setBusy(true);
        try {
            await invoke("sync_dictionary_now");
            // 結果は、状態の表示に出る
        } catch (error) {
            toast("同期できませんでした", { description: describeError(error) });
        } finally {
            setBusy(false);
            loadConfig();
            loadStatus();
            onSyncedRef.current();
        }
    };

    const error = status?.error ? (ERRORS[status.error] ?? OTHER_ERROR) : null;

    if (sync === null) {
        return (
            <Section title="ほかの PC との同期">
                <LoadState what="同期の設定" error={loadError} reload={loadConfig} />
            </Section>
        );
    }
    const drive = sync.drive_connection !== "";
    const started = drive || sync.folder !== "";

    // 同期先を足すときは、ここに 1 つ足す（1 つが 1 行になる）
    const destinations: Destination[] = [
        {
            id: "google-drive",
            icon: Cloud,
            title: "Google ドライブ",
            recommendation: "iPhone・iPad 版の KuzuKey と同期する場合は、こちらを選んでください。",
            description:
                "Google にログインします。ほかの端末でも、同じ Google アカウントを選びます。KuzuKey が読み書きするのは、自分で作った同期用のファイルだけです。パソコンの Google ドライブのフォルダーを選んだ端末とは、そろいません。",
            current: drive ? sync.drive_account || "アカウントを確認できません" : null,
            available: driveAvailable,
            changeLabel: status?.error === "sign_in_required" ? "もう一度ログイン" : "アカウントを変更",
            connect: signIn,
            waiting: signingIn
                ? { message: "ブラウザーで Google にログインしてください。", cancel: cancelSignIn }
                : null,
        },
        {
            id: "folder",
            icon: Folder,
            title: "フォルダー",
            description: "OneDrive や Dropbox など、端末どうしで共有しているフォルダーを選びます。iPhone・iPad では選べないサービスがあります。",
            current: !drive && sync.folder !== "" ? sync.folder : null,
            available: true,
            changeLabel: "フォルダーを変更",
            connect: choose,
            waiting: null,
        },
    ];

    return (
        <Section title="ほかの PC との同期">
            <Card className="space-y-3 p-4">
                <p className="text-xs text-muted-foreground">
                    同じ同期先を選んだ端末の間で、ユーザー辞書の単語をそろえます。
                    単語と読み（コメントを含む）は、暗号化せずに保存します。自分だけが使うアカウントやフォルダーを選んでください。
                </p>
                {started && !sync.enable && (
                    <p className="text-xs text-muted-foreground">
                        同期を止めています（フォルダーのファイルは残してあります）
                    </p>
                )}
                {sync.enable && (
                    <div className="space-y-1 text-xs">
                        <p>
                            <span className="text-muted-foreground">最後の同期: </span>
                            {status && status.last_success_at > 0 ? formatTime(status.last_success_at) : "まだありません"}
                        </p>
                        {status && status.devices > 0 && (
                            <p>
                                <span className="text-muted-foreground">見つかった端末: </span>
                                この端末を含めて{status.devices}台
                            </p>
                        )}
                    </div>
                )}
                {sync.enable && error && (
                    <p role="alert" className="text-xs text-destructive">
                        {error}
                    </p>
                )}
                {sync.enable && status?.newer_version && (
                    <p className="text-xs text-muted-foreground">
                        新しい版の KuzuKey が書いたファイルがあり、使っていません。KuzuKey を更新してください
                    </p>
                )}
                {sync.enable && status?.future_stamp && (
                    <p className="text-xs text-muted-foreground">
                        1 日以上先の時刻の記録があります。ほかの PC の日時が進みすぎていないか確かめてください
                    </p>
                )}
                {started && (
                    <div className="flex flex-wrap items-center gap-2">
                        {/* 止めた後と再開した後にフォーカスが残るように、1 つのボタンにする */}
                        <Button
                            ref={primaryRef}
                            type="button"
                            variant="secondary"
                            className="aria-disabled:opacity-50"
                            aria-disabled={busy}
                            onClick={() => {
                                if (busy) return;
                                void (sync.enable ? now() : resume());
                            }}
                        >
                            {sync.enable ? "今すぐ同期" : "同期を再開"}
                        </Button>
                        {sync.enable && (
                            <Button
                                type="button"
                                variant="outline"
                                className="aria-disabled:opacity-50"
                                aria-disabled={busy}
                                onClick={() => {
                                    if (busy) return;
                                    void stop();
                                }}
                            >
                                同期を止める
                            </Button>
                        )}
                    </div>
                )}
            </Card>
            <SettingCard ref={destinationsRef} tabIndex={-1} role="group" aria-label="同期先">
                {destinations
                    .filter(({ available, current }) => available || current !== null)
                    .map((destination) => (
                        <DestinationRow
                            key={destination.id}
                            destination={destination}
                            started={started}
                            enabled={sync.enable}
                            busy={busy}
                        />
                    ))}
            </SettingCard>
        </Section>
    );
}

/** 同期先の 1 行。使っている同期先には、そのアカウントやフォルダーを示す。 */
function DestinationRow({
    destination: { icon: Icon, title, recommendation, description, current, available, changeLabel, connect, waiting },
    started,
    enabled,
    busy,
}: {
    destination: Destination;
    started: boolean;
    enabled: boolean;
    busy: boolean;
}) {
    const connectLabel = started ? "この同期先に変える" : "同期を始める";
    return (
        <SettingRow
            icon={<Icon aria-hidden className="size-6 flex-none" />}
            title={title}
            description={
                <>
                    {recommendation && (
                        <span className="mb-1 block font-medium text-foreground">{recommendation}</span>
                    )}
                    {description}
                    {current !== null && (
                        <span className="mt-1 block text-foreground [overflow-wrap:anywhere]">
                            {enabled ? "使用中" : "停止中"}: {current}
                        </span>
                    )}
                    {waiting && (
                        <span role="status" className="mt-1 block text-foreground">
                            {waiting.message}
                        </span>
                    )}
                </>
            }
        >
            {(label) =>
                (waiting || available) && (
                    // 始めると同じボタンが取り消しになるので、二重クリックと Enter の押し続けは 1 回だけ受ける
                    <Button
                        type="button"
                        variant={waiting || started ? "outline" : "secondary"}
                        className="aria-disabled:opacity-50"
                        aria-describedby={label["aria-labelledby"]}
                        aria-disabled={!waiting && busy}
                        onKeyDown={(event) => {
                            if (event.repeat && event.key === "Enter") event.preventDefault();
                        }}
                        onClick={(event) => {
                            if (event.detail > 1) return;
                            if (waiting) waiting.cancel();
                            else if (!busy) connect();
                        }}
                    >
                        {waiting ? "ログインを取り消す" : current !== null ? changeLabel : connectLabel}
                    </Button>
                )
            }
        </SettingRow>
    );
}
