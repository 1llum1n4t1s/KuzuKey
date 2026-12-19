import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Type, ALargeSmall, Bold, BookOpen, SunMoon } from "lucide-react";
import { useTheme, type Theme } from "@/components/theme-provider";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { OptionSelect } from "@/components/option-select";
import appIcon from "../../src-tauri/icons/64x64.png";
import { LoadState, Page, Section, SettingCard, SettingRow } from "@/components/page";
import { BUNDLED_FAMILY } from "@/lib/bundled-font";
import { useFlushOnClose } from "@/lib/close";
import { useConfig, type AppConfig } from "@/lib/config";

// 設定ファイルでは、同梱の IBM Plex Sans JP を空文字で表す（Select は空の値を持てないので、画面では別の値に置き換える）
const BUNDLED_VALUE = "__bundled__";
const DEFAULT_SIZE = 14;
// ui.exe が受け付ける名前（crates/shared の AppearanceConfig::sanitized と同じ条件）。それ以外は選べても使われない
const usableFontName = (name: string) =>
    [...name].length <= 100 && !/[\u0000-\u001f\u007f-\u009f"\\'<>;{}]/.test(name);
const THEMES = [
    { value: "auto", label: "自動（Windows の設定）" },
    { value: "light", label: "ライト" },
    { value: "dark", label: "ダーク" },
];
const MIN_SIZE = 8;
const MAX_SIZE = 48;
// 見本の候補。1 ページの件数は crates/shared の CANDIDATE_PAGE_SIZE（5）と同じ
const SAMPLES = [
    "今日はいい天気ですね",
    "今日は良い天気ですね",
    "今日はいい天気です",
    "きょうはいいてんきですね",
    "キョウハイイテンキデスネ",
];

const clampSize = (size: number) =>
    Math.min(MAX_SIZE, Math.max(MIN_SIZE, Math.round(size)));

export const Appearance = () => {
    const { config, error, reload, save } = useConfig();
    const windowTheme = useTheme();
    const [fonts, setFonts] = useState<string[]>([]);
    // 文字の大きさの入力途中の値。null なら保存済みの値を表示する
    const [sizeDraft, setSizeDraft] = useState<string | null>(null);

    useEffect(() => {
        invoke<string[]>("list_fonts").then((names) => setFonts(names.filter(usableFontName))).catch(() => setFonts([]));
    }, []);

    const theme = config && (THEMES.some((t) => t.value === config.appearance.theme) ? config.appearance.theme : "auto");
    // 設定アプリの窓の配色を、表示中の値に合わせる（保存できずに戻ったときも）
    useEffect(() => {
        if (theme) windowTheme.setTheme(theme as Theme);
    }, [theme]);

    const change = (value: Partial<AppConfig["appearance"]>) =>
        save((data) => {
            data.appearance = { ...data.appearance, ...value };
        });

    // 入力の途中（空・範囲外）では保存せず、確定したときに範囲へ丸めて保存する
    const commitSize = () => {
        if (!config || sizeDraft === null) return;
        setSizeDraft(null);
        const parsed = Number(sizeDraft);
        if (sizeDraft.trim() === "" || !Number.isFinite(parsed)) return;
        const next = clampSize(parsed);
        if (next !== clampSize(config.appearance.font_size)) change({ font_size: next });
    };
    useFlushOnClose(commitSize);

    if (!config || !theme) {
        return (
            <Page>
                <LoadState what="設定" error={error} reload={reload} />
            </Page>
        );
    }

    const family = config.appearance.font_family;
    const size = clampSize(config.appearance.font_size);

    const selectValue = family === "" ? BUNDLED_VALUE : family;
    const options = family !== "" && !fonts.includes(family) ? [family, ...fonts] : fonts;
    const fontOptions = [
        { value: BUNDLED_VALUE, label: "IBM Plex Sans JP（同梱）" },
        ...options.filter((name) => name !== BUNDLED_FAMILY).map((name) => ({ value: name, label: name })),
    ];
    const previewFamily = family === "" ? `"${BUNDLED_FAMILY}"` : `"${family}", "${BUNDLED_FAMILY}"`;
    const previewStyle = {
        fontFamily: `${previewFamily}, "Yu Gothic UI", "Meiryo UI", sans-serif`,
        fontSize: `${size}px`,
        fontWeight: config.appearance.bold ? 700 : 400,
    };

    return (
        <Page>
            <Section title="プレビュー">
                <div
                    role="img"
                    aria-label="候補ウィンドウと入力モードの表示の見本"
                    className="kz-preview flex max-h-[238px] items-start gap-4 overflow-auto rounded-lg p-2"
                    data-theme={theme}
                >
                    <div className="kz-preview-surface kz-preview-candidates" style={previewStyle}>
                        <ol className="kz-preview-list">
                            {SAMPLES.map((sample, index) => (
                                <li key={sample} data-selected={index === 2 ? "" : undefined}>
                                    <span>{sample}</span>
                                </li>
                            ))}
                        </ol>
                        <div className="kz-preview-footer">
                            <img src={appIcon} alt="" width="16" height="16" />
                            <span>3/12</span>
                        </div>
                    </div>
                    <div
                        className="kz-preview-surface flex size-16 flex-none items-center justify-center"
                        style={{ ...previewStyle, fontSize: "26px" }}
                    >
                        あ
                    </div>
                </div>
            </Section>
            <Section title="表示の設定">
                <SettingCard>
                    <SettingRow
                        icon={<SunMoon />}
                        title="配色"
                        description="候補ウィンドウ、入力モード表示、この設定アプリに使います"
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                value={theme}
                                options={THEMES}
                                onValueChange={(value) => change({ theme: value })}
                            />
                        )}
                    </SettingRow>
                    <SettingRow
                        icon={<Type />}
                        title="フォント"
                        description="候補と入力モード表示の書体です"
                    >
                        {(label) => (
                            <OptionSelect
                                {...label}
                                className="w-56"
                                contentClassName="max-h-80"
                                value={selectValue}
                                options={fontOptions}
                                onValueChange={(value) => change({ font_family: value === BUNDLED_VALUE ? "" : value })}
                            />
                        )}
                    </SettingRow>
                    <SettingRow
                        icon={<ALargeSmall />}
                        title="文字の大きさ"
                        description={`候補の文字（${MIN_SIZE}〜${MAX_SIZE}、既定は ${DEFAULT_SIZE}）`}
                    >
                        {(label) => (
                            <Input
                                {...label}
                                type="number"
                                className="w-24"
                                min={MIN_SIZE}
                                max={MAX_SIZE}
                                step={1}
                                value={sizeDraft ?? String(size)}
                                onChange={(event) => setSizeDraft(event.target.value)}
                                onBlur={commitSize}
                                onKeyDown={(event) => {
                                    if (event.key === "Enter" && !event.nativeEvent.isComposing && event.keyCode !== 229) {
                                        commitSize();
                                    }
                                }}
                            />
                        )}
                    </SettingRow>
                    <SettingRow
                        icon={<Bold />}
                        title="太字"
                        description="候補と入力モード表示の文字を太くします"
                    >
                        {(label) => (
                            <Switch
                                {...label}
                                checked={config.appearance.bold}
                                onCheckedChange={(value) => change({ bold: value })}
                            />
                        )}
                    </SettingRow>
                    <SettingRow
                        icon={<BookOpen />}
                        title="語釈を表示"
                        description="選んでいる候補の意味を、候補ウィンドウに出します（Wiktionary・日本語 WordNet・Wikipedia・AI の補足）"
                    >
                        {(label) => (
                            <Switch
                                {...label}
                                checked={config.appearance.show_gloss}
                                onCheckedChange={(value) => change({ show_gloss: value })}
                            />
                        )}
                    </SettingRow>
                </SettingCard>
            </Section>
        </Page>
    );
};
