import { Hash, RotateCcw, Space, Zap } from "lucide-react";
import { knownValue, OptionSelect } from "@/components/option-select";
import { AppModes } from "@/components/app-modes";
import { LoadState, Page, Section, SettingCard, SettingRow, SwitchRow } from "@/components/page";
import { useConfig } from "@/lib/config";

const WIDTHS = [
    { value: "full", label: "常に全角" },
    { value: "half", label: "常に半角" },
];

const SPACE_WIDTHS = [{ value: "auto", label: "自動（全角）" }, ...WIDTHS];
const NUMBER_WIDTHS = [{ value: "auto", label: "自動" }, ...WIDTHS];

export const InputSettings = () => {
    const { config, error, reload, save, change } = useConfig();

    if (!config) {
        return (
            <Page>
                <LoadState what="設定" error={error} reload={reload} />
            </Page>
        );
    }

    return (
        <Page>
            <Section title="入力中の動作">
                <SettingCard>
                    <SwitchRow
                        icon={<Zap />}
                        title="ライブ変換"
                        description="入力しながら、変換結果を表示します。オフにすると、かなのまま入力し、Space キーで変換します（候補は入力中も表示します）"
                        checked={config.input.live_conversion}
                        onCheckedChange={(value) => change("input", { live_conversion: value })}
                    />
                    <SwitchRow
                        icon={<RotateCcw />}
                        title="ローマ字立ち直り"
                        description="「w」を続けて打っても「っ」にせず、「www」と入力します。オフにすると「っっw」になります"
                        checked={config.input.roman_recovery}
                        onCheckedChange={(value) => change("input", { roman_recovery: value })}
                    />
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
                                value={knownValue(SPACE_WIDTHS, config.keys.space_width, "auto")}
                                options={SPACE_WIDTHS}
                                onValueChange={(space_width) => change("keys", { space_width })}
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
                                value={knownValue(NUMBER_WIDTHS, config.keys.number_width, "auto")}
                                options={NUMBER_WIDTHS}
                                onValueChange={(number_width) => change("keys", { number_width })}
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
