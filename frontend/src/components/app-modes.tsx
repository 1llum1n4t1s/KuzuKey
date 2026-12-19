// アプリごとの入力モード（settings.json の `input.initial_mode`・`input.app_modes`）
import { useState } from "react";
import { AppWindow, Trash2 } from "lucide-react";
import { OptionSelect } from "@/components/option-select";
import { SettingCard, SettingRow, SubRow } from "@/components/page";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { AppConfig } from "@/lib/config";

const MODES = [
    { value: "latin", label: "半角英数" },
    { value: "kana", label: "ひらがな" },
];

/** 入力した名前を exe の名前にする。パスを貼り付けたときは、ファイル名だけを使う。 */
const exeName = (text: string) => {
    const name = text.trim().replace(/"/g, "").split(/[\\/]/).pop() ?? "";
    return name && !name.toLowerCase().endsWith(".exe") ? `${name}.exe` : name;
};

export function AppModes({
    input,
    save,
}: {
    input: AppConfig["input"];
    save: (apply: (data: AppConfig) => void) => void;
}) {
    const [app, setApp] = useState("");
    const [mode, setMode] = useState("kana");

    const change = (apply: (input: AppConfig["input"]) => Partial<AppConfig["input"]>) =>
        save((data) => {
            data.input = { ...data.input, ...apply(data.input) };
        });
    const without = (rules: AppConfig["input"]["app_modes"], name: string) =>
        rules.filter((rule) => rule.app.toLowerCase() !== name.toLowerCase());

    const add = (event: React.FormEvent) => {
        event.preventDefault();
        const name = exeName(app);
        if (!name) return;
        change((current) => ({ app_modes: [...without(current.app_modes, name), { app: name, mode }] }));
        setApp("");
    };

    return (
        <SettingCard>
            <SettingRow
                icon={<AppWindow />}
                title="最初の入力モード"
                description="アプリで最初に KuzuKey を使うときのモードです。切り替えた後は、アプリを閉じるまで、そのモードを保ちます"
            >
                {(label) => (
                    <OptionSelect
                        {...label}
                        className="w-36"
                        value={input.initial_mode}
                        options={MODES}
                        onValueChange={(value) => change(() => ({ initial_mode: value }))}
                    />
                )}
            </SettingRow>
            {input.app_modes.map((rule) => (
                <SubRow key={rule.app} className="flex items-center gap-3">
                    <span className="min-w-0 flex-1 text-sm [overflow-wrap:anywhere]">{rule.app}</span>
                    <OptionSelect
                        aria-label={`${rule.app} の最初の入力モード`}
                        className="w-36"
                        value={rule.mode}
                        options={MODES}
                        onValueChange={(value) =>
                            change((current) => ({
                                app_modes: current.app_modes.map((other) =>
                                    other.app === rule.app ? { ...other, mode: value } : other,
                                ),
                            }))
                        }
                    />
                    <Button
                        variant="ghost"
                        size="icon"
                        aria-label={`${rule.app} の指定を削除`}
                        onClick={() => change((current) => ({ app_modes: without(current.app_modes, rule.app) }))}
                    >
                        <Trash2 />
                    </Button>
                </SubRow>
            ))}
            <SubRow>
                <form onSubmit={add} className="flex items-center gap-3">
                    <Input
                        className="min-w-0 flex-1"
                        aria-label="アプリの実行ファイル名"
                        placeholder="アプリの実行ファイル名（例: code.exe）"
                        value={app}
                        onChange={(event) => setApp(event.target.value)}
                    />
                    <OptionSelect
                        aria-label="追加するアプリの入力モード"
                        className="w-36"
                        value={mode}
                        options={MODES}
                        onValueChange={setMode}
                    />
                    <Button type="submit" variant="secondary" disabled={!exeName(app)}>
                        追加
                    </Button>
                </form>
            </SubRow>
        </SettingCard>
    );
}
