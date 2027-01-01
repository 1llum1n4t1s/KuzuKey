import { useEffect, useRef, useState } from "react";
import { Bot, User } from "lucide-react";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { ModelStatus, useModelStatus } from "@/components/model-status";
import { Section, SettingCard, SettingRow, SubRow } from "@/components/page";
import { useFlushOnClose } from "@/lib/close";
import type { AppConfig } from "@/lib/config";

/** 入力が止まってから保存するまでの時間 */
const SAVE_DELAY_MS = 600;

/** 「変換」の、ニューラル変換を使うかどうかと変換プロファイル。 */
export function ZenzaiSettings({
    config,
    save,
}: {
    config: AppConfig;
    save: (apply: (data: AppConfig) => void) => Promise<boolean>;
}) {
    const { status, retry } = useModelStatus("neural_model_status");
    const enableSwitch = useRef<HTMLButtonElement>(null);

    const [draft, setDraft] = useState<string | null>(null);
    const draftRef = useRef<string | null>(null);
    const sentRef = useRef<string | null>(null);
    const composingRef = useRef(false);
    const timerRef = useRef<number | undefined>(undefined);

    const commit = (closing = false) => {
        window.clearTimeout(timerRef.current);
        const text = draftRef.current;
        if (text === null || text === sentRef.current || (composingRef.current && !closing)) return;
        sentRef.current = text;
        const profile = text.trim();
        save((data) => {
            data.zenzai = { ...data.zenzai, profile };
        }).then((saved) => {
            sentRef.current = null;
            if (saved && draftRef.current === text && text === profile) {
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

    const commitRef = useRef(commit);
    commitRef.current = commit;
    useEffect(() => () => commitRef.current(), []);
    useFlushOnClose(() => commit(true));

    const zenzai = config.zenzai;
    const usable = status?.state !== "unsupported";
    const profileDisabled = !usable || !zenzai.enable;

    return (
        <Section title="ニューラルかな漢字変換">
            <SettingCard>
                <SettingRow
                    icon={<Bot />}
                    title="ニューラル変換を有効化"
                    description="ニューラルモデルで、かな漢字変換の精度を高めます。CPU だけで動き（AVX2 などの命令が必要）、既定は無効です。有効にすると、モデル（Mitsume v1、約 630 MB）をダウンロードします"
                >
                    {(label) => (
                        <Switch
                            {...label}
                            ref={enableSwitch}
                            checked={zenzai.enable}
                            className="aria-disabled:cursor-not-allowed aria-disabled:opacity-50"
                            aria-disabled={!usable && !zenzai.enable}
                            onCheckedChange={(enable) => {
                                if (enable && !usable) return;
                                save((data) => {
                                    data.zenzai = { ...data.zenzai, enable };
                                });
                            }}
                        />
                    )}
                </SettingRow>
                <SubRow className="text-xs text-muted-foreground">
                    ダウンロードが終わるまでは、辞書だけで変換します。無効にしても、取得済みのモデルは残ります。使っている間はメモリを約 500 MB 使います
                </SubRow>
                <ModelStatus
                    status={status}
                    retry={retry}
                    enable={zenzai.enable}
                    feature="ニューラル変換"
                    focus={enableSwitch}
                />
                <SettingRow
                    className="flex-wrap gap-y-3"
                    icon={<User />}
                    title="変換プロファイル"
                    description={
                        "氏名や所属など、あなたについての情報です。指定すると、プロファイルに応じた変換候補が表示されます" +
                        (usable && !zenzai.enable ? "。ニューラル変換を有効にすると入力できます" : "")
                    }
                >
                    {(label) => (
                        <Textarea
                            {...label}
                            className="basis-full"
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
                            onBlur={() => {
                                if (draftRef.current !== null && !composingRef.current) edit(draftRef.current.trim());
                                commit();
                            }}
                        />
                    )}
                </SettingRow>
            </SettingCard>
        </Section>
    );
}
