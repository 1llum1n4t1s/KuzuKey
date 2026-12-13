import { useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { RefreshCcw, Download } from "lucide-react";
import { Switch } from "@/components/ui/switch";
import { Card, LoadState, Page, Section, SettingRow } from "@/components/page";
import { useConfig } from "@/lib/config";

export const General = () => {
    const [version, setVersion] = useState<string | null>(null);
    const { config, error, reload, save } = useConfig();

    useEffect(() => {
        getVersion()
            .then((value) => setVersion(`v${value}`))
            .catch(() => setVersion("版を取得できません"));
    }, []);

    return (
        <Page>
            <Section title="バージョンと更新プログラム">
                <Card className="flex items-center gap-4 p-4">
                    <RefreshCcw />
                    <p className="flex-1 text-sm font-medium leading-none">{version ?? "読み込み中…"}</p>
                </Card>
                {config ? (
                    <Card>
                        <SettingRow
                            icon={<Download />}
                            title="自動アップデート"
                            description="新しい版を自動で確かめて取得し、次に管理者がサインインしたときに入れ替えます"
                        >
                            {(label) => (
                                <Switch
                                    {...label}
                                    checked={config.update.auto_update}
                                    onCheckedChange={(value) =>
                                        save((data) => {
                                            data.update = { ...data.update, auto_update: value };
                                        })
                                    }
                                />
                            )}
                        </SettingRow>
                    </Card>
                ) : (
                    <LoadState what="設定" error={error} reload={reload} />
                )}
            </Section>
        </Page>
    );
};
