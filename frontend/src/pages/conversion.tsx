import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { Zap } from "lucide-react";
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

export const Conversion = () => {
    const [live, setLive] = useState(true);
    const [learning, setLearning] = useState(true);
    const [loaded, setLoaded] = useState(false);

    useEffect(() => {
        invoke<any>("get_config")
            .then((data) => {
                setLive(data.input?.live_conversion ?? true);
                setLearning(data.learning?.enable ?? true);
                setLoaded(true);
            })
            .catch((error) => console.error("Failed to load config:", error));
    }, []);

    // 読み込んだ設定の、変えた項目だけを重ねて保存する
    const save = async (apply: (data: any) => void) => {
        try {
            const data = await invoke<any>("get_config");
            apply(data);
            await invoke("update_config", { newConfig: data });
        } catch (error) {
            console.error("Failed to save config:", error);
            toast("設定を保存できませんでした");
        }
    };

    const changeLive = (value: boolean) => {
        setLive(value);
        save((data) => {
            data.input = { ...data.input, live_conversion: value };
        });
    };

    const changeLearning = (value: boolean) => {
        setLearning(value);
        save((data) => {
            data.learning = { ...data.learning, enable: value };
        });
    };

    const clearHistory = async () => {
        try {
            await invoke("reset_learning");
            toast("入力履歴を消去しました");
        } catch (error) {
            toast(typeof error === "string" ? error : "入力履歴を消去できませんでした");
        }
    };

    return (
        <div className="space-y-8">
            <section className="space-y-2">
                <h1 className="text-sm font-bold text-foreground">変換</h1>
                <div className="flex items-center space-x-4 rounded-xl border bg-card p-4">
                    <Zap />
                    <div className="flex-1 space-y-1">
                        <p className="text-sm font-medium leading-none">ライブ変換</p>
                        <p className="text-xs text-muted-foreground">
                            入力しながら、変換結果を表示します。オフにすると、かなのまま入力し、Space キーで変換します
                        </p>
                    </div>
                    <Switch checked={live} disabled={!loaded} onCheckedChange={changeLive} />
                </div>
            </section>
            <section className="space-y-2">
                <h1 className="text-sm font-bold text-foreground">学習</h1>
                <div className="space-y-4 rounded-xl border bg-card p-4">
                    <p className="text-sm">入力の精度を高めるために、入力履歴を使用する</p>
                    <div className="flex items-center space-x-3">
                        <Switch checked={learning} disabled={!loaded} onCheckedChange={changeLearning} />
                        <span className="text-sm">{learning ? "オン" : "オフ"}</span>
                    </div>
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
                                <AlertDialogAction onClick={clearHistory}>消去する</AlertDialogAction>
                            </AlertDialogFooter>
                        </AlertDialogContent>
                    </AlertDialog>
                </div>
            </section>
        </div>
    );
};
