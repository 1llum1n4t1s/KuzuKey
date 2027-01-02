import { CaseSensitive, Check, Hash, Highlighter, ListFilter, Sparkles, SpellCheck } from "lucide-react";
import { Button } from "@/components/ui/button";
import { knownValue, OptionSelect } from "@/components/option-select";
import { LoadState, Page, Section, SettingCard, SettingRow, SwitchRow } from "@/components/page";
import { ZenzaiSettings } from "@/components/zenzai-settings";
import { useConfig } from "@/lib/config";

const KINDS = [
    { key: "hiragana", label: "ひらがな" },
    { key: "katakana", label: "全角カタカナ" },
    { key: "half_katakana", label: "半角カタカナ" },
    { key: "romaji", label: "ローマ字" },
] as const;

const CHARSETS = [
    { value: "all", label: "すべて" },
    { value: "no-ivs", label: "IVS を除く" },
    { value: "no-surrogate", label: "サロゲート ペアを除く" },
    { value: "shift-jis", label: "Shift JIS のみ" },
    { value: "jis-x-0208", label: "JIS X 0208 のみ" },
    { value: "print-standard", label: "印刷標準字体のみ" },
];

const NUMBER_WIDTHS = [
    { value: "typed", label: "打った幅に合わせる" },
    { value: "half", label: "常に半角" },
];

export const Conversion = () => {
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
            <ZenzaiSettings config={config} save={save} />
            <Section title="入力の補正">
                <SettingCard>
                    <SwitchRow
                        icon={<SpellCheck />}
                        title="打ち間違いの補正"
                        description="ローマ字の打ち間違い（arigatpu・arigatoi など）を直した読みの変換を、候補に出します。確かなときは先頭に出します"
                        checked={config.input.typo_correction}
                        onCheckedChange={(value) => change("input", { typo_correction: value })}
                    />
                    <SwitchRow
                        icon={<Highlighter />}
                        title="校正支援"
                        description="ら抜き・れ足す・さ入れ言葉、二重敬語、助詞の重なりを見つけたとき、直した候補を 2 番目に出します。打ったとおりの候補は変えません"
                        checked={config.input.proofreading}
                        onCheckedChange={(value) => change("input", { proofreading: value })}
                    />
                </SettingCard>
            </Section>
            <Section title="変換候補">
                <SettingCard>
                    <SettingRow
                        icon={<CaseSensitive />}
                        title="文字の種類"
                        description="読みをそのまま書いた候補のうち、一覧に含めるものを選びます"
                    >
                        {(label) => (
                            <div {...label} role="group" className="grid shrink-0 grid-cols-2 gap-2">
                                {KINDS.map(({ key, label }) => {
                                    const on = config.candidates[key];
                                    return (
                                        <Button
                                            key={key}
                                            size="sm"
                                            variant={on ? "default" : "outline"}
                                            aria-pressed={on}
                                            className="justify-start"
                                            onClick={() =>
                                                change("candidates", { [key]: !on })
                                            }
                                        >
                                            <Check className={on ? undefined : "invisible"} />
                                            {label}
                                        </Button>
                                    );
                                })}
                            </div>
                        )}
                    </SettingRow>
                    <SwitchRow
                        icon={<Sparkles />}
                        title="予測候補"
                        description="入力中に、入力履歴と辞書の言葉を一覧の先頭に出します。Tab キーで選びます"
                        checked={config.candidates.prediction}
                        onCheckedChange={(value) => change("candidates", { prediction: value })}
                    />
                    <SettingRow
                        icon={<Hash />}
                        title="候補の数字"
                        description="全角の数字を打ったときの、変換候補の数字の幅です。「常に半角」では、「３だい」が「3台」になります"
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                value={knownValue(NUMBER_WIDTHS, config.candidates.number_width, "typed")}
                                options={NUMBER_WIDTHS}
                                onValueChange={(value) =>
                                    change("candidates", { number_width: value })
                                }
                            />
                        )}
                    </SettingRow>
                    <SettingRow
                        icon={<ListFilter />}
                        title="文字セット"
                        description="選んだ範囲に無い文字を含む候補を、一覧に出しません"
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                value={knownValue(CHARSETS, config.candidates.charset, "no-ivs")}
                                options={CHARSETS}
                                onValueChange={(value) =>
                                    change("candidates", { charset: value })
                                }
                            />
                        )}
                    </SettingRow>
                </SettingCard>
            </Section>
        </Page>
    );
};
