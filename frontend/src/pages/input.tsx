import { Hash, Highlighter, RotateCcw, Space, SpellCheck, Zap } from "lucide-react";
import { Switch } from "@/components/ui/switch";
import { OptionSelect } from "@/components/option-select";
import { AppModes } from "@/components/app-modes";
import { LoadState, Page, Section, SettingCard, SettingRow } from "@/components/page";
import { useConfig, type KeyConfig } from "@/lib/config";

const WIDTHS = [
    { value: "full", label: "常に全角" },
    { value: "half", label: "常に半角" },
];

export const InputSettings = () => {
    const { config, error, reload, save } = useConfig();

    const changeKeys = (value: Partial<KeyConfig>) =>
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

    return (
        <Page>
            <Section title="入力中の変換">
                <SettingCard>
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
                </SettingCard>
            </Section>
            <Section title="文字の幅（ひらがな入力）" note="変更は、数秒以内に反映されます">
                <SettingCard>
                    <SettingRow
                        icon={<Space />}
                        title="スペース"
                        description="入力していないときの Space キーで出る空白です。Shift + Space は反対の幅になります"
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                value={config.keys.space_width}
                                options={[{ value: "auto", label: "自動（全角）" }, ...WIDTHS]}
                                onValueChange={(space_width) => changeKeys({ space_width })}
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
                                value={config.keys.number_width}
                                options={[{ value: "auto", label: "自動" }, ...WIDTHS]}
                                onValueChange={(number_width) => changeKeys({ number_width })}
                            />
                        )}
                    </SettingRow>
                </SettingCard>
            </Section>
            <Section title="入力モード">
                <AppModes input={config.input} save={save} />
            </Section>
        </Page>
    );
};
