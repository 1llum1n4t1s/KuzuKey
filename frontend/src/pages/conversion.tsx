import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { History, RotateCcw, SpellCheck, Zap } from "lucide-react";
import { buttonVariants } from "@/components/ui/button";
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
import { AppModes } from "@/components/app-modes";
import { Card, LoadState, Page, Section, SettingRow, SubRow } from "@/components/page";
import { describeError, useConfig } from "@/lib/config";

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
                        description="ローマ字の打ち間違いでアルファベットが残ったとき、直した読みの変換も候補に出します"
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
