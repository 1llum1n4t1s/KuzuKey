import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { CaseSensitive, Check, Hash, History, ListFilter, NotebookPen, Repeat, Sparkles } from "lucide-react";
import { Button, buttonVariants } from "@/components/ui/button";
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
    AlertDialogTrigger,
} from "@/components/ui/alert-dialog";
import { OptionSelect } from "@/components/option-select";
import { LoadState, Page, Section, SettingCard, SettingRow, SubRow, SwitchRow } from "@/components/page";
import { RewriteSettings } from "@/components/rewrite-settings";
import { ZenzaiSettings } from "@/components/zenzai-settings";
import { describeError, useConfig } from "@/lib/config";

// 設定ファイルには 1〜10 を書ける。一覧に無い値は、足して表示する
const thresholdOptions = (current: number) =>
    [...new Set([1, 2, 3, 5, current])]
        .sort((a, b) => a - b)
        .map((count) => ({ value: String(count), label: count === 1 ? "1 回目（すぐ覚える）" : `${count} 回目` }));

const KINDS = [
    { key: "hiragana", label: "ひらがな" },
    { key: "katakana", label: "全角カタカナ" },
    { key: "half_katakana", label: "半角カタカナ" },
    { key: "romaji", label: "ローマ字" },
] as const;

const CHARSETS = [
    { value: "all", label: "すべて" },
    { value: "no-ivs", label: "IVS を除く" },
    { value: "no-surrogate", label: "サロゲート ペアを除く" },
    { value: "shift-jis", label: "Shift JIS のみ" },
    { value: "jis-x-0208", label: "JIS X 0208 のみ" },
    { value: "print-standard", label: "印刷標準字体のみ" },
];

const NUMBER_WIDTHS = [
    { value: "typed", label: "打った幅に合わせる" },
    { value: "half", label: "常に半角" },
];

export const Conversion = () => {
    const { config, error, reload, save, change } = useConfig();

    const clearHistory = async () => {
        try {
            await invoke("reset_learning");
            toast("入力履歴を消去しました");
        } catch (error) {
            toast("入力履歴を消去できませんでした", { description: describeError(error) });
        }
    };

    if (!config) {
        return (
            <Page>
                <LoadState what="設定" error={error} reload={reload} />
            </Page>
        );
    }

    return (
        <Page>
            <ZenzaiSettings config={config} save={save} />
            <RewriteSettings config={config} save={save} />
            <Section title="変換候補">
                <SettingCard>
                    <SettingRow
                        icon={<CaseSensitive />}
                        title="文字の種類"
                        description="読みをそのまま書いた候補のうち、一覧に含めるものを選びます"
                    >
                        {(label) => (
                            <div {...label} role="group" className="grid shrink-0 grid-cols-2 gap-2">
                                {KINDS.map(({ key, label }) => {
                                    const on = config.candidates[key];
                                    return (
                                        <Button
                                            key={key}
                                            size="sm"
                                            variant={on ? "default" : "outline"}
                                            aria-pressed={on}
                                            className="justify-start"
                                            onClick={() =>
                                                change("candidates", { [key]: !on })
                                            }
                                        >
                                            <Check className={on ? undefined : "invisible"} />
                                            {label}
                                        </Button>
                                    );
                                })}
                            </div>
                        )}
                    </SettingRow>
                    <SwitchRow
                        icon={<Sparkles />}
                        title="予測候補"
                        description="入力中に、入力履歴と辞書の言葉を一覧の先頭に出します。Tab キーで選びます"
                        checked={config.candidates.prediction}
                        onCheckedChange={(value) => change("candidates", { prediction: value })}
                    />
                    <SettingRow
                        icon={<Hash />}
                        title="候補の数字"
                        description="全角の数字を打ったときの、変換候補の数字の幅です。「常に半角」では、「３だい」が「3台」になります"
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                value={config.candidates.number_width}
                                options={NUMBER_WIDTHS}
                                onValueChange={(value) =>
                                    change("candidates", { number_width: value })
                                }
                            />
                        )}
                    </SettingRow>
                    <SettingRow
                        icon={<ListFilter />}
                        title="文字セット"
                        description="選んだ範囲に無い文字を含む候補を、一覧に出しません"
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                value={config.candidates.charset}
                                options={CHARSETS}
                                onValueChange={(value) =>
                                    change("candidates", { charset: value })
                                }
                            />
                        )}
                    </SettingRow>
                </SettingCard>
            </Section>
            <Section title="学習">
                <SettingCard>
                    <SwitchRow
                        icon={<History />}
                        title="入力履歴の学習"
                        description="入力の精度を高めるために、入力履歴を使用します"
                        checked={config.learning.enable}
                        onCheckedChange={(value) => change("learning", { enable: value })}
                    />
                    <SettingRow
                        icon={<Repeat />}
                        title="覚えるまでの回数"
                        description="同じ読みで同じ語を、この回数だけ確定したら覚えます。間違えて確定した語を覚えにくくするには、2 回目以降にします"
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                disabled={!config.learning.enable}
                                value={String(config.learning.threshold)}
                                options={thresholdOptions(config.learning.threshold)}
                                onValueChange={(value) =>
                                    change("learning", { threshold: Number(value) })
                                }
                            />
                        )}
                    </SettingRow>
                    <SwitchRow
                        icon={<NotebookPen />}
                        title="訂正の記録"
                        description="最初に出た変換と違うものを確定したとき、読みと両方の表記、すぐ前後の文章（それぞれ 30 文字まで）をこの PC に残します。誤変換を調べるためのもので、変換には使いません"
                        checked={config.learning.record_corrections}
                        onCheckedChange={(value) => change("learning", { record_corrections: value })}
                    />
                    <SubRow>
                        <AlertDialog>
                            <AlertDialogTrigger className={buttonVariants({ variant: "secondary" })}>
                                入力履歴の消去
                            </AlertDialogTrigger>
                            <AlertDialogContent>
                                <AlertDialogHeader>
                                    <AlertDialogTitle>入力履歴を消去しますか？</AlertDialogTitle>
                                    <AlertDialogDescription>
                                        覚えた変換と訂正の記録がすべて消え、元に戻せません。ユーザー辞書は消えません。
                                    </AlertDialogDescription>
                                </AlertDialogHeader>
                                <AlertDialogFooter>
                                    <AlertDialogCancel>キャンセル</AlertDialogCancel>
                                    <AlertDialogAction
                                        className={buttonVariants({ variant: "destructive" })}
                                        onClick={clearHistory}
                                    >
                                        消去する
                                    </AlertDialogAction>
                                </AlertDialogFooter>
                            </AlertDialogContent>
                        </AlertDialog>
                    </SubRow>
                </SettingCard>
            </Section>
        </Page>
    );
};
