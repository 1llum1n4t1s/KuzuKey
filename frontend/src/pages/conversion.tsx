import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { History, Zap } from "lucide-react";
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
import { LoadState, Page, Section, SettingRow } from "@/components/page";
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
            <Page title="変換">
                <LoadState what="設定" error={error} reload={reload} />
            </Page>
        );
    }

    return (
        <Page title="変換">
            <Section title="入力中の変換">
                <SettingRow
                    className="rounded-xl border bg-card"
                    icon={<Zap />}
                    title="ライブ変換"
                    description="入力しながら、変換結果を表示します。オフにすると、かなのまま入力し、Space キーで変換します"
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
            </Section>
            <Section title="学習">
                <div className="rounded-xl border bg-card">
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
                    <div className="border-t py-3 pl-14 pr-4">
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
                    </div>
                </div>
            </Section>
        </Page>
    );
};
