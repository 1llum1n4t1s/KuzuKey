import { useEffect, useId, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Bot, User } from "lucide-react";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { LoadState, Page, Section, SettingRow } from "@/components/page";
import { useFlushOnClose } from "@/lib/close";
import { describeError, useConfig } from "@/lib/config";

/** 入力が止まってから保存するまでの時間 */
const SAVE_DELAY_MS = 600;

export const Zenzai = () => {
    const { config, error, reload, save } = useConfig();
    const id = useId();

    // 使えないときの理由。undefined は確認中、null は使える
    const [unavailable, setUnavailable] = useState<string | null | undefined>(undefined);
    useEffect(() => {
        invoke("zenzai_available")
            .then(() => setUnavailable(null))
            .catch((cause) => setUnavailable(describeError(cause)));
    }, []);

    // プロファイルの入力中の文字。null なら保存済みの値を表示する
    const [draft, setDraft] = useState<string | null>(null);
    const draftRef = useRef<string | null>(null);
    const sentRef = useRef<string | null>(null);
    const composingRef = useRef(false);
    const timerRef = useRef<number | undefined>(undefined);

    // 窓を閉じるときは、変換中の文字も保存する
    const commit = (closing = false) => {
        window.clearTimeout(timerRef.current);
        const text = draftRef.current;
        if (text === null || text === sentRef.current || (composingRef.current && !closing)) return;
        sentRef.current = text;
        save((data) => {
            data.zenzai = { ...data.zenzai, profile: text };
        }).then((saved) => {
            sentRef.current = null;
            // 保存できなかった文字は入力欄に残し、次に欄を離れたときに保存し直す
            if (saved && draftRef.current === text) {
                draftRef.current = null;
                setDraft(null);
            }
        });
    };

    const edit = (text: string) => {
        draftRef.current = text;
        setDraft(text);
        window.clearTimeout(timerRef.current);
        if (!composingRef.current) timerRef.current = window.setTimeout(() => commitRef.current(), SAVE_DELAY_MS);
    };

    // 別のページへ移るときに、まだ保存していない文字を保存する
    const commitRef = useRef(commit);
    commitRef.current = commit;
    useEffect(() => () => commitRef.current(), []);
    useFlushOnClose(() => commit(true));

    if (!config) {
        return (
            <Page title="Zenzai">
                <LoadState what="設定" error={error} reload={reload} />
            </Page>
        );
    }
    const zenzai = config.zenzai;
    const usable = unavailable === null;
    const profileDisabled = !usable || !zenzai.enable;
    const titleId = `${id}-profile`;
    const noteId = `${id}-note`;

    return (
        <Page title="Zenzai">
            <Section title="ニューラルかな漢字変換">
                <div className="rounded-xl border bg-card">
                    <SettingRow
                        icon={<Bot />}
                        title="Zenzai を有効化"
                        description="ニューラルモデルで、かな漢字変換の精度を高めます。CPU だけで動き（AVX2 などの命令が必要）、既定は無効です"
                    >
                        {(label) => (
                            <Switch
                                {...label}
                                checked={zenzai.enable}
                                // 使えなくなった場合も、オフにはできる
                                disabled={!usable && !zenzai.enable}
                                onCheckedChange={(enable) =>
                                    save((data) => {
                                        data.zenzai = { ...data.zenzai, enable };
                                    })
                                }
                            />
                        )}
                    </SettingRow>
                    {typeof unavailable === "string" && (
                        <p role="status" className="border-t py-3 pl-14 pr-4 text-xs text-destructive">
                            {unavailable}
                        </p>
                    )}
                </div>
                <div className="space-y-3 rounded-xl border bg-card p-4">
                    <div className="flex items-center gap-4">
                        <User />
                        <div className="flex-1 space-y-1">
                            <p id={titleId} className="text-sm font-medium leading-none">
                                変換プロファイル
                            </p>
                            <p id={noteId} className="text-xs text-muted-foreground">
                                氏名や所属など、あなたについての情報です。指定すると、プロファイルに応じた変換候補が表示されます
                                {usable && !zenzai.enable && "。Zenzai を有効にすると入力できます"}
                            </p>
                        </div>
                    </div>
                    <Textarea
                        aria-labelledby={titleId}
                        aria-describedby={noteId}
                        placeholder="例）山田太郎、数学科の学生。"
                        value={draft ?? zenzai.profile}
                        disabled={profileDisabled}
                        onChange={(event) => edit(event.target.value)}
                        onCompositionStart={() => {
                            composingRef.current = true;
                            window.clearTimeout(timerRef.current);
                        }}
                        onCompositionEnd={(event) => {
                            composingRef.current = false;
                            edit(event.currentTarget.value);
                            commit();
                        }}
                        onBlur={() => commit()}
                    />
                </div>
            </Section>
        </Page>
    );
};
