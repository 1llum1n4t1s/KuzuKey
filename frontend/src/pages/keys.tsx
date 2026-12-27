import { useId } from "react";
import { SlidersHorizontal, SquareStack, WandSparkles } from "lucide-react";
import { OptionSelect } from "@/components/option-select";
import { LoadState, Page, Section, SettingCard, SettingRow, SubRow, SwitchRow } from "@/components/page";
import { useConfig } from "@/lib/config";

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

const REWRITE_KEYS = [
    { value: "ctrl-henkan", label: "Ctrl + 変換" },
    { value: "ctrl-shift-space", label: "Ctrl + Shift + Space" },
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
            { value: "other-width-space", label: "別幅スペース" },
            { value: "ime-toggle", label: "IME-オン/オフ" },
            { value: "none", label: "なし" },
        ],
    },
];

export const Keys = () => {
    const { config, error, reload, change } = useConfig();
    const id = useId();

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
                <SettingCard>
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
                                onValueChange={(template) => change("keys", { template })}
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
                </SettingCard>
            </Section>
            <Section title="キーの割り当て">
                <SettingCard>
                    <SwitchRow
                        icon={<SlidersHorizontal />}
                        title="各キーに機能を割り当てる"
                        description={
                            keys.custom
                                ? "下のキーに、選んだ機能を割り当てます"
                                : "オンにすると、無変換・変換・Ctrl + Space・Shift + Space に機能を割り当てられます"
                        }
                        checked={keys.custom}
                        onCheckedChange={(custom) => change("keys", { custom })}
                    />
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
                                    onValueChange={(value) => change("keys", { [assignment.key]: value })}
                                />
                            </SubRow>
                        ))}
                    <SettingRow
                        icon={<WandSparkles />}
                        title="文章の言い換え"
                        description="選択した文章の言い換えと翻訳を始めるキーです。言い換えは「変換」でオンにします。変換キーの無いキーボードでは Ctrl + Shift + Space を選びます"
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                value={keys.rewrite}
                                options={REWRITE_KEYS}
                                onValueChange={(rewrite) => change("keys", { rewrite })}
                            />
                        )}
                    </SettingRow>
                </SettingCard>
            </Section>
        </Page>
    );
};
