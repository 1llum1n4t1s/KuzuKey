import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { Check, Highlighter, History, Languages, ListFilter, Repeat, RotateCcw, Sparkles, SpellCheck, Zap } from "lucide-react";
import { Button, buttonVariants } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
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
import { AppModes } from "@/components/app-modes";
import { Card, LoadState, Page, Section, SettingRow, SubRow } from "@/components/page";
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

export const Conversion = () => {
    const { config, error, reload, save } = useConfig();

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
            <Section title="入力中の変換">
                <Card>
                    <SettingRow
                        icon={<Zap />}
                        title="ライブ変換"
                        description="入力しながら、変換結果を表示します。オフにすると、かなのまま入力し、Space キーで変換します（候補は入力中も表示します）"
                    >
                        {(label) => (
                            <Switch
                                {...label}
                                checked={config.input.live_conversion}
                                onCheckedChange={(value) =>
                                    save((data) => {
                                        data.input = { ...data.input, live_conversion: value };
                                    })
                                }
                            />
                        )}
                    </SettingRow>
                    <SettingRow
                        icon={<RotateCcw />}
                        title="ローマ字立ち直り"
                        description="「w」を続けて打っても「っ」にせず、「www」と入力します。オフにすると「っっw」になります"
                    >
                        {(label) => (
                            <Switch
                                {...label}
                                checked={config.input.roman_recovery}
                                onCheckedChange={(value) =>
                                    save((data) => {
                                        data.input = { ...data.input, roman_recovery: value };
                                    })
                                }
                            />
                        )}
                    </SettingRow>
                    <SettingRow
                        icon={<SpellCheck />}
                        title="打ち間違いの補正"
                        description="ローマ字の打ち間違い（arigatpu・arigatoi など）を直した読みの変換を、候補に出します。確かなときは先頭に出します"
                    >
                        {(label) => (
                            <Switch
                                {...label}
                                checked={config.input.typo_correction}
                                onCheckedChange={(value) =>
                                    save((data) => {
                                        data.input = { ...data.input, typo_correction: value };
                                    })
                                }
                            />
                        )}
                    </SettingRow>
                    <SettingRow
                        icon={<Highlighter />}
                        title="校正支援"
                        description="ら抜き・れ足す・さ入れ言葉、二重敬語、助詞の重なりを見つけたとき、直した候補を 2 番目に出します。打ったとおりの候補は変えません"
                    >
                        {(label) => (
                            <Switch
                                {...label}
                                checked={config.input.proofreading}
                                onCheckedChange={(value) =>
                                    save((data) => {
                                        data.input = { ...data.input, proofreading: value };
                                    })
                                }
                            />
                        )}
                    </SettingRow>
                </Card>
            </Section>
            <Section title="変換候補">
                <Card>
                    <SettingRow
                        icon={<Languages />}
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
                                                save((data) => {
                                                    data.candidates = { ...data.candidates, [key]: !on };
                                                })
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
                    <SettingRow
                        icon={<Sparkles />}
                        title="予測候補"
                        description="入力中に、入力履歴と辞書の言葉を一覧の先頭に出します。Tab キーで選びます"
                    >
                        {(label) => (
                            <Switch
                                {...label}
                                checked={config.candidates.prediction}
                                onCheckedChange={(value) =>
                                    save((data) => {
                                        data.candidates = { ...data.candidates, prediction: value };
                                    })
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
                                    save((data) => {
                                        data.candidates = { ...data.candidates, charset: value };
                                    })
                                }
                            />
                        )}
                    </SettingRow>
                </Card>
            </Section>
            <Section title="入力モード">
                <AppModes input={config.input} save={save} />
            </Section>
            <Section title="学習">
                <Card>
                    <SettingRow
                        icon={<History />}
                        title="入力履歴の学習"
                        description="入力の精度を高めるために、入力履歴を使用します"
                    >
                        {(label) => (
                            <Switch
                                {...label}
                                checked={config.learning.enable}
                                onCheckedChange={(value) =>
                                    save((data) => {
                                        data.learning = { ...data.learning, enable: value };
                                    })
                                }
                            />
                        )}
                    </SettingRow>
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
                                    save((data) => {
                                        data.learning = { ...data.learning, threshold: Number(value) };
                                    })
                                }
                            />
                        )}
                    </SettingRow>
                    <SubRow>
                        <AlertDialog>
                            <AlertDialogTrigger className={buttonVariants({ variant: "secondary" })}>
                                入力履歴の消去
                            </AlertDialogTrigger>
                            <AlertDialogContent>
                                <AlertDialogHeader>
                                    <AlertDialogTitle>入力履歴を消去しますか？</AlertDialogTitle>
                                    <AlertDialogDescription>
                                        覚えた変換がすべて消え、元に戻せません。ユーザー辞書は消えません。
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
                </Card>
            </Section>
        </Page>
    );
};
