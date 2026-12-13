import { useId } from "react";
import { Keyboard, SquareStack } from "lucide-react";
import { Switch } from "@/components/ui/switch";
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from "@/components/ui/select";
import { LoadState, Page, Section, SettingRow } from "@/components/page";
import { useConfig, type KeyConfig } from "@/lib/config";

const TEMPLATES = [
    { value: "ms-ime", label: "Microsoft IME" },
    { value: "atok", label: "ATOK" },
];

// テンプレートで変わるキー（crates/client/src/engine/keymap.rs の map と同じ）
const TEMPLATE_KEYS = [
    { action: "半角英数に変換", values: ["Ctrl+T", "Ctrl+@"] },
    { action: "確定", values: ["なし", "Ctrl+M・Ctrl+N"] },
    { action: "前の文字を削除", values: ["なし", "Ctrl+H"] },
    { action: "全文字削除", values: ["なし", "Ctrl+["] },
];

const ON_OFF = [
    { value: "ime-toggle", label: "IME-オン/オフ" },
    { value: "ime-on", label: "IME-オン" },
    { value: "ime-off", label: "IME-オフ" },
    { value: "none", label: "なし" },
];

type Assignment = "muhenkan" | "henkan" | "ctrl_space" | "shift_space";

const ASSIGNMENTS: { key: Assignment; label: string; options: { value: string; label: string }[] }[] = [
    { key: "muhenkan", label: "無変換キー", options: ON_OFF },
    { key: "henkan", label: "変換キー", options: ON_OFF },
    {
        key: "ctrl_space",
        label: "Ctrl + Space",
        options: [
            { value: "none", label: "なし" },
            { value: "ime-toggle", label: "IME-オン/オフ" },
        ],
    },
    {
        key: "shift_space",
        label: "Shift + Space",
        options: [
            { value: "other-width-space", label: "別幅スペース（全角）" },
            { value: "ime-toggle", label: "IME-オン/オフ" },
            { value: "none", label: "なし" },
        ],
    },
];

export const Keys = () => {
    const { config, error, reload, save } = useConfig();
    const id = useId();

    const change = (value: Partial<KeyConfig>) =>
        save((data) => {
            data.keys = { ...data.keys, ...value };
        });

    if (!config) {
        return (
            <Page title="キー設定">
                <LoadState what="設定" error={error} reload={reload} />
            </Page>
        );
    }
    const keys = config.keys;

    return (
        <Page title="キー設定" note="変更は、数秒以内に反映されます">
            <Section title="キーテンプレート">
                <div className="rounded-xl border bg-card">
                    <SettingRow
                        icon={<SquareStack />}
                        title="テンプレート"
                        description="入力中の編集と変換に使うキーを選びます"
                    >
                        {(label) => (
                            <Select value={keys.template} onValueChange={(template) => change({ template })}>
                                <SelectTrigger {...label} className="w-52">
                                    <SelectValue />
                                </SelectTrigger>
                                <SelectContent>
                                    {TEMPLATES.map((t) => (
                                        <SelectItem key={t.value} value={t.value}>
                                            {t.label}
                                        </SelectItem>
                                    ))}
                                </SelectContent>
                            </Select>
                        )}
                    </SettingRow>
                    <div className="space-y-2 border-t py-3 pl-14 pr-4 text-xs">
                        <table className="w-full">
                            <caption className="pb-1 text-left text-muted-foreground">
                                テンプレートで変わるキー（入力中）
                            </caption>
                            <thead className="text-left text-muted-foreground">
                                <tr>
                                    <th className="py-1 font-medium">操作</th>
                                    {TEMPLATES.map((t) => (
                                        <th
                                            key={t.value}
                                            className={
                                                "py-1 font-medium " +
                                                (keys.template === t.value ? "font-bold text-foreground" : "")
                                            }
                                        >
                                            {t.label}
                                            {keys.template === t.value && "（選択中）"}
                                        </th>
                                    ))}
                                </tr>
                            </thead>
                            <tbody>
                                {TEMPLATE_KEYS.map((row) => (
                                    <tr key={row.action} className="border-t">
                                        <th scope="row" className="py-1 text-left font-normal">
                                            {row.action}
                                        </th>
                                        {row.values.map((value, index) => (
                                            <td key={index} className="py-1">
                                                {value}
                                            </td>
                                        ))}
                                    </tr>
                                ))}
                            </tbody>
                        </table>
                        <p className="text-muted-foreground">
                            F6〜F10 と Ctrl+U・I・O・P（ひらがな・カタカナ・全角英数への変換）は共通です
                        </p>
                    </div>
                </div>
            </Section>
            <Section title="キーの割り当て">
                <div className="rounded-xl border bg-card">
                    <SettingRow
                        icon={<Keyboard />}
                        title="各キーに機能を割り当てる"
                        description={
                            keys.custom
                                ? "下のキーに、選んだ機能を割り当てます"
                                : "オンにすると、無変換・変換・Ctrl + Space・Shift + Space に機能を割り当てられます"
                        }
                    >
                        {(label) => (
                            <Switch {...label} checked={keys.custom} onCheckedChange={(custom) => change({ custom })} />
                        )}
                    </SettingRow>
                    {keys.custom &&
                        ASSIGNMENTS.map((assignment) => (
                            <div
                                key={assignment.key}
                                className="flex items-center justify-between border-t py-3 pl-14 pr-4"
                            >
                                <p id={`${id}-${assignment.key}`} className="text-sm">
                                    {assignment.label}
                                </p>
                                <Select
                                    value={keys[assignment.key]}
                                    onValueChange={(value) => change({ [assignment.key]: value })}
                                >
                                    <SelectTrigger aria-labelledby={`${id}-${assignment.key}`} className="w-52">
                                        <SelectValue />
                                    </SelectTrigger>
                                    <SelectContent>
                                        {assignment.options.map((o) => (
                                            <SelectItem key={o.value} value={o.value}>
                                                {o.label}
                                            </SelectItem>
                                        ))}
                                    </SelectContent>
                                </Select>
                            </div>
                        ))}
                </div>
            </Section>
        </Page>
    );
};
