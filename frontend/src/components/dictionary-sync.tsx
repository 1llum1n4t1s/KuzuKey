import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Card, LoadState, Section } from "@/components/page";
import { describeError, enqueue, type AppConfig } from "@/lib/config";

type SyncConfig = AppConfig["dictionary_sync"];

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
};
const OTHER_ERROR = "同期できませんでした";

const POLL_MS = 5000;

const formatTime = (millis: number) => new Date(millis).toLocaleString("ja-JP");

/** ユーザー辞書ページの「ほかの PC との同期」。フォルダーを選ぶと、同じフォルダーを選んだ PC と語がそろう。 */
export function DictionarySync({ onSynced }: { onSynced: () => void }) {
    const [sync, setSync] = useState<SyncConfig | null>(null);
    const [status, setStatus] = useState<SyncStatus | null>(null);
    const [busy, setBusy] = useState(false);
    const [loadError, setLoadError] = useState<string | null>(null);
    // 同期の状態が更新されたとき（今すぐ同期、別の PC の変更を取り込んだ定期の同期）に、一覧を読み直してもらう
    const onSyncedRef = useRef(onSynced);
    onSyncedRef.current = onSynced;
    const checkedAt = useRef<number | null>(null);

    // 読めないときは「未設定」にしない（同期中でも、始める操作を出してしまうため）。読めていた値は残す
    const loadConfig = useCallback(() => {
        setLoadError(null);
        enqueue(() => invoke<AppConfig>("get_config"))
            .then((config) => setSync(config.dictionary_sync ?? { enable: false, folder: "" }))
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

    useEffect(() => {
        loadConfig();
        loadStatus();
    }, [loadConfig, loadStatus]);

    // 同期が動いている間は、状態を時々読み直す
    useEffect(() => {
        if (!sync?.enable) return;
        const timer = window.setInterval(loadStatus, POLL_MS);
        return () => window.clearInterval(timer);
    }, [sync?.enable, loadStatus]);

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
            await invoke("stop_dictionary_sync");
            toast("同期を止めました");
        }, "同期を止められませんでした");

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
    const started = sync.folder !== "";

    return (
        <Section title="ほかの PC との同期">
            <Card className="space-y-3 p-4">
                <p className="text-xs text-muted-foreground">
                    同じフォルダー（OneDrive など、PC 同士で共有されるフォルダー）を選んだ PC の間で、ユーザー辞書をそろえます。
                    選んだフォルダーには語（読み・語句・コメント）がそのまま保存されます。自分だけが使うフォルダーを選んでください。
                </p>
                {started && (
                    <div className="space-y-1 text-xs [overflow-wrap:anywhere]">
                        <p>
                            <span className="text-muted-foreground">フォルダー: </span>
                            {sync.folder}
                        </p>
                        {sync.enable ? (
                            <>
                                <p>
                                    <span className="text-muted-foreground">最終同期: </span>
                                    {status && status.last_success_at > 0
                                        ? formatTime(status.last_success_at)
                                        : "まだ同期していません"}
                                </p>
                                {status && status.devices > 0 && (
                                    <p>
                                        <span className="text-muted-foreground">見つかった PC: </span>
                                        {status.devices} 台（この PC を含む）
                                    </p>
                                )}
                            </>
                        ) : (
                            <p className="text-muted-foreground">同期を止めています（フォルダーのファイルは残してあります）</p>
                        )}
                    </div>
                )}
                {sync?.enable && error && (
                    <p role="alert" className="text-xs text-destructive">
                        {error}
                    </p>
                )}
                {sync?.enable && status?.newer_version && (
                    <p className="text-xs text-muted-foreground">
                        新しい版の KuzuKey が書いたファイルがあり、使っていません。KuzuKey を更新してください
                    </p>
                )}
                {sync?.enable && status?.future_stamp && (
                    <p className="text-xs text-muted-foreground">
                        1 日以上先の時刻の記録があります。ほかの PC の日時が進みすぎていないか確かめてください
                    </p>
                )}
                <div className="flex flex-wrap items-center gap-2">
                    {!started ? (
                        <Button type="button" variant="secondary" disabled={busy} onClick={choose}>
                            フォルダーを選んで同期を始める
                        </Button>
                    ) : sync.enable ? (
                        <>
                            <Button type="button" variant="secondary" disabled={busy} onClick={now}>
                                今すぐ同期
                            </Button>
                            <Button type="button" variant="outline" disabled={busy} onClick={choose}>
                                フォルダーを変更
                            </Button>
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
                        </>
                    )}
                </div>
            </Card>
        </Section>
    );
}
