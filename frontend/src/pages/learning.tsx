import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { History, NotebookPen, Repeat } from "lucide-react";
import { buttonVariants } from "@/components/ui/button";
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
import { describeError, useConfig } from "@/lib/config";

const thresholdOptions = (current: number) =>
    [...new Set([1, 2, 3, 5, current])]
        .sort((a, b) => a - b)
        .map((count) => ({ value: String(count), label: count === 1 ? "1 回目（すぐ覚える）" : `${count} 回目` }));

export const Learning = () => {
    const { config, error, reload, change } = useConfig();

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

    const threshold = Math.min(10, Math.max(1, config.learning.threshold));

    return (
        <Page>
            <Section title="変換の学習">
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
                                value={String(threshold)}
                                options={thresholdOptions(threshold)}
                                onValueChange={(value) =>
                                    change("learning", { threshold: Number(value) })
                                }
                            />
                        )}
                    </SettingRow>
                </SettingCard>
            </Section>
            <Section title="記録と消去">
                <SettingCard>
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
