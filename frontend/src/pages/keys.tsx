import { useId } from "react";
import { Hash, Keyboard, Space, SquareStack } from "lucide-react";
import { Switch } from "@/components/ui/switch";
import { OptionSelect } from "@/components/option-select";
import { Card, LoadState, Page, Section, SettingRow, SubRow } from "@/components/page";
import { useConfig, type KeyConfig } from "@/lib/config";

const TEMPLATES = [
    { value: "ms-ime", label: "Microsoft IME" },
    { value: "atok", label: "ATOK" },
    { value: "macos", label: "macOS" },
];

// テンプレートで変わるキー（crates/client/src/engine/keymap.rs の map と同じ）
const TEMPLATE_KEYS = [
    { action: "ひらがな・カタカナに変換", values: ["Ctrl+U・I", "Ctrl+U・I", "Ctrl+J・K"] },
    { action: "半角英数に変換", values: ["Ctrl+T", "Ctrl+@", "Ctrl+:"] },
    { action: "確定", values: ["Ctrl+M", "Ctrl+M", "なし"] },
    { action: "文節を確定（変換中は注目文節）", values: ["Ctrl+N・Ctrl+↓", "Ctrl+N・↓（↓は一覧を閉じているとき）", "なし"] },
    { action: "前の文字を削除", values: ["Ctrl+H", "Ctrl+H", "Ctrl+H"] },
    { action: "全文字削除", values: ["なし", "Ctrl+[", "なし"] },
    { action: "文節の長さ（変換中）", values: ["Shift+←→・Ctrl+K・L", "←→・Ctrl+K・L", "Shift+←→・Ctrl+I・W・O"] },
    { action: "Esc（変換中）", values: ["読みに戻す", "全文字削除", "読みに戻す"] },
];

const ON_OFF = [
    { value: "ime-toggle", label: "IME-オン/オフ" },
    { value: "ime-on", label: "IME-オン" },
    { value: "ime-off", label: "IME-オフ" },
    { value: "none", label: "なし" },
];

const WIDTHS = [
    { value: "full", label: "常に全角" },
    { value: "half", label: "常に半角" },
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
            { value: "other-width-space", label: "別幅スペース" },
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
            <Page>
                <LoadState what="設定" error={error} reload={reload} />
            </Page>
        );
    }
    const keys = config.keys;

    return (
        <Page note="変更は、数秒以内に反映されます">
            <Section title="キーテンプレート">
                <Card>
                    <SettingRow
                        icon={<SquareStack />}
                        title="テンプレート"
                        description="入力中の編集と変換に使うキーを選びます"
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                value={keys.template}
                                options={TEMPLATES}
                                onValueChange={(template) => change({ template })}
                            />
                        )}
                    </SettingRow>
                    <SubRow className="space-y-2 text-xs">
                        <table className="w-full">
                            <caption className="pb-1 text-left text-muted-foreground">
                                テンプレートで変わるキー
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
                            F6〜F10 の文字種の変換と、無変換キーは共通です
                        </p>
                    </SubRow>
                </Card>
            </Section>
            <Section title="文字の幅（ひらがな入力）">
                <Card className="divide-y">
                    <SettingRow
                        icon={<Space />}
                        title="スペース"
                        description="入力していないときの Space キーで出る空白です。Shift + Space は反対の幅になります"
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                value={keys.space_width}
                                options={[{ value: "auto", label: "自動（全角）" }, ...WIDTHS]}
                                onValueChange={(space_width) => change({ space_width })}
                            />
                        )}
                    </SettingRow>
                    <SettingRow
                        icon={<Hash />}
                        title="数字"
                        description="「自動」では、テンキーは半角、ほかの数字キーは全角になります"
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                value={keys.number_width}
                                options={[{ value: "auto", label: "自動" }, ...WIDTHS]}
                                onValueChange={(number_width) => change({ number_width })}
                            />
                        )}
                    </SettingRow>
                </Card>
            </Section>
            <Section title="キーの割り当て">
                <Card>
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
                            <SubRow key={assignment.key} className="flex items-center justify-between">
                                <p id={`${id}-${assignment.key}`} className="text-sm">
                                    {assignment.label}
                                </p>
                                <OptionSelect
                                    aria-labelledby={`${id}-${assignment.key}`}
                                    className="w-56"
                                    value={keys[assignment.key]}
                                    options={assignment.options}
                                    onValueChange={(value) => change({ [assignment.key]: value })}
                                />
                            </SubRow>
                        ))}
                </Card>
            </Section>
        </Page>
    );
};
