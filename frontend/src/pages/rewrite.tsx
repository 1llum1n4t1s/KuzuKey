import { useRef } from "react";
import { Command, Globe, TextSelect, WandSparkles } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { ModelStatus, useModelStatus } from "@/components/model-status";
import { OptionSelect } from "@/components/option-select";
import { LoadState, Page, Section, SettingCard, SettingRow, SubRow, SwitchRow } from "@/components/page";
import { useConfig } from "@/lib/config";

const LICENSE_URL =
    "https://huggingface.co/tencent/Hy-MT3-1.8B/blob/3e6f986e50bc409f31168973183bf653b236174d/LICENSE.txt";

const LANGUAGES = [
    { value: "english", label: "英語" },
    { value: "chinese", label: "中国語（簡体字）" },
    { value: "korean", label: "韓国語" },
];

const REWRITE_KEYS = [
    { value: "ctrl-henkan", label: "Ctrl + 変換" },
    { value: "ctrl-shift-space", label: "Ctrl + Shift + Space" },
    { value: "none", label: "なし" },
];

/** 文章の言い換えと翻訳。オンにすると server がモデルをダウンロードする。 */
export const Rewrite = () => {
    const { config, error, reload, change } = useConfig();
    const { status, retry } = useModelStatus("rewrite_status");
    const enableSwitch = useRef<HTMLButtonElement>(null);

    if (!config) {
        return (
            <Page>
                <LoadState what="設定" error={error} reload={reload} />
            </Page>
        );
    }

    const enable = config.rewrite.enable;

    return (
        <Page>
            <Section title="AI モデル">
                <SettingCard>
                    <SettingRow
                        icon={<WandSparkles />}
                        title="言い換えと翻訳を使う"
                        description="選択した文章の誤字を直して整えたり、丁寧・くだけた・短い言い方に直したり、外国語や日本語に翻訳したりします。この PC の中で処理し、文章を外部に送りません"
                    >
                        {(label) => (
                            <Switch
                                {...label}
                                ref={enableSwitch}
                                checked={enable}
                                className="aria-disabled:cursor-not-allowed aria-disabled:opacity-50"
                                aria-disabled={status?.state === "unsupported" && !enable}
                                onCheckedChange={(value) => {
                                    if (value && status?.state === "unsupported") return;
                                    change("rewrite", { enable: value });
                                }}
                            />
                        )}
                    </SettingRow>
                    <SubRow className="space-y-1 text-xs text-muted-foreground">
                        <p>
                            オンにするとモデル（Hy-MT3-1.8B、約 1.35
                            GB）をダウンロードします。オフにしても、取得済みのモデルは残ります。使っている間はメモリを約 2.1 GB
                            使います
                        </p>
                        <p>意味が変わることがあります。選ぶ前に確かめてください</p>
                    </SubRow>
                    <ModelStatus
                        status={status}
                        retry={retry}
                        enable={enable}
                        feature="言い換え"
                        focus={enableSwitch}
                    />
                    <SubRow className="flex flex-wrap items-center justify-between gap-3 text-xs text-muted-foreground">
                        <p>モデルのライセンスは Apache License 2.0 です</p>
                        <Button asChild variant="secondary" size="sm">
                            <a href={LICENSE_URL} target="_blank" rel="noopener noreferrer">
                                条文を開く
                            </a>
                        </Button>
                    </SubRow>
                </SettingCard>
            </Section>
            <Section title="始め方と翻訳先">
                <SettingCard>
                    <SwitchRow
                        icon={<TextSelect />}
                        title="選択した文章の上にボタンを出す"
                        description={
                            "文章を範囲選択すると、すぐ上に「言い換え・翻訳」ボタンを出します。オフにしても、キーで始められます" +
                            (enable ? "" : "。言い換えと翻訳を使うと切り替えられます")
                        }
                        checked={config.rewrite.selection_button}
                        disabled={!enable}
                        onCheckedChange={(value) =>
                            change("rewrite", { selection_button: value })
                        }
                    />
                    <SettingRow
                        icon={<Command />}
                        title="始めるキー"
                        description={
                            "文章を選択して押すと、言い換えと翻訳を始めます。変換キーの無いキーボードでは Ctrl + Shift + Space を選びます" +
                            (enable ? "" : "。言い換えと翻訳を使うと切り替えられます")
                        }
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                disabled={!enable}
                                value={config.keys.rewrite}
                                options={REWRITE_KEYS}
                                onValueChange={(rewrite) => change("keys", { rewrite })}
                            />
                        )}
                    </SettingRow>
                    <SettingRow
                        icon={<Globe />}
                        title="翻訳先の言語"
                        description={
                            "日本語の文章を、選んだ言語に翻訳します。日本語を含まない文章は、日本語に翻訳します" +
                            (enable ? "" : "。言い換えと翻訳を使うと切り替えられます")
                        }
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                disabled={!enable}
                                value={
                                    LANGUAGES.some(({ value }) => value === config.rewrite.translate_to)
                                        ? config.rewrite.translate_to
                                        : "english"
                                }
                                options={LANGUAGES}
                                onValueChange={(value) =>
                                    change("rewrite", { translate_to: value })
                                }
                            />
                        )}
                    </SettingRow>
                </SettingCard>
            </Section>
        </Page>
    );
};
