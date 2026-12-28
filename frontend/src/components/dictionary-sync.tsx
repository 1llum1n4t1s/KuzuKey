import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Card, LoadState, Section } from "@/components/page";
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

    const driveButton = (title: string, variant: "secondary" | "outline" = "outline") =>
        driveAvailable && (
            <Button type="button" variant={variant} disabled={busy} onClick={signIn}>
                {title}
            </Button>
        );

    return (
        <Section title="ほかの PC との同期">
            <Card className="space-y-3 p-4">
                <p className="text-xs text-muted-foreground">
                    同じ Google アカウントか、同じフォルダーを選んだ端末の間で、ユーザー辞書の単語をそろえます。iPhone、iPad 版の KuzuKey とも使えます。
                    単語と読み（コメントを含む）は、暗号化せずに保存します。自分だけが使うアカウントやフォルダーを選んでください。
                </p>
                {started && (
                    <div className="space-y-1 text-xs [overflow-wrap:anywhere]">
                        <p>
                            <span className="text-muted-foreground">{drive ? "Google ドライブ: " : "フォルダー: "}</span>
                            {drive ? sync.drive_account || "アカウントを確認できません" : sync.folder}
                        </p>
                        {sync.enable ? (
                            <>
                                <p>
                                    <span className="text-muted-foreground">最後の同期: </span>
                                    {status && status.last_success_at > 0
                                        ? formatTime(status.last_success_at)
                                        : "まだありません"}
                                </p>
                                {status && status.devices > 0 && (
                                    <p>
                                        <span className="text-muted-foreground">見つかった端末: </span>
                                        この端末を含めて{status.devices}台
                                    </p>
                                )}
                            </>
                        ) : (
                            <p className="text-muted-foreground">同期を止めています（フォルダーのファイルは残してあります）</p>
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
                {signingIn && (
                    <p role="status" className="text-xs text-muted-foreground">
                        ブラウザーで Google にログインしてください。
                    </p>
                )}
                <div className="flex flex-wrap items-center gap-2">
                    {!started ? (
                        <>
                            {driveButton("Google ドライブで同期を始める", "secondary")}
                            <Button type="button" variant="secondary" disabled={busy} onClick={choose}>
                                フォルダーを選んで同期を始める
                            </Button>
                        </>
                    ) : sync.enable ? (
                        <>
                            <Button type="button" variant="secondary" disabled={busy} onClick={now}>
                                今すぐ同期
                            </Button>
                            {drive ? (
                                <>
                                    {status?.error === "sign_in_required" &&
                                        driveButton("Google にもう一度ログイン", "secondary")}
                                    {driveButton("Google アカウントを変更")}
                                    <Button type="button" variant="outline" disabled={busy} onClick={choose}>
                                        フォルダーでの同期に変える
                                    </Button>
                                </>
                            ) : (
                                <>
                                    <Button type="button" variant="outline" disabled={busy} onClick={choose}>
                                        フォルダーを変更
                                    </Button>
                                    {driveButton("Google ドライブでの同期に変える")}
                                </>
                            )}
                            <Button type="button" variant="outline" disabled={busy} onClick={stop}>
                                同期を止める
                            </Button>
                        </>
                    ) : (
                        <>
                            <Button type="button" variant="secondary" disabled={busy} onClick={resume}>
                                同期を再開
                            </Button>
                            <Button type="button" variant="outline" disabled={busy} onClick={choose}>
                                フォルダーを変更
                            </Button>
                            {driveButton("Google ドライブでの同期に変える")}
                        </>
                    )}
                    {signingIn && (
                        <Button type="button" variant="outline" onClick={cancelSignIn}>
                            ログインを取り消す
                        </Button>
                    )}
                </div>
                {driveAvailable && !started && (
                    <p className="text-xs text-muted-foreground">
                        Google にログインします。KuzuKey が読み書きするのは、自分で作った同期用のファイルだけです。ほかの端末でも、同じ Google アカウントを選びます。パソコンの Google ドライブのフォルダーを選んだ端末とは、そろいません。
                    </p>
                )}
            </Card>
        </Section>
    );
}
