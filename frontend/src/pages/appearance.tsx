import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Type, ALargeSmall, SunMoon } from "lucide-react";
import { useTheme, type Theme } from "@/components/theme-provider";
import { Input } from "@/components/ui/input";
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from "@/components/ui/select";
import { LoadState, Page, Section, SettingRow } from "@/components/page";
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
            <Page title="外観">
                <LoadState what="設定" error={error} reload={reload} />
            </Page>
        );
    }

    const family = config.appearance.font_family;
    const size = clampSize(config.appearance.font_size);

    const selectValue = family === "" ? BUNDLED_VALUE : family;
    const options = family !== "" && !fonts.includes(family) ? [family, ...fonts] : fonts;
    const previewFamily = family === "" ? `"${BUNDLED_FAMILY}"` : `"${family}", "${BUNDLED_FAMILY}"`;
    const previewStyle = {
        fontFamily: `${previewFamily}, "Yu Gothic UI", "Meiryo UI", sans-serif`,
        fontSize: `${size}px`,
    };

    return (
        <Page title="外観">
            <Section title="プレビュー">
                <div
                    role="img"
                    aria-label="候補ウィンドウと入力モードの表示の見本"
                    className="kz-preview flex max-h-[238px] items-start gap-4 overflow-auto rounded-lg p-2"
                    data-theme={theme}
                    style={{ backgroundColor: "light-dark(#F2F2F7, #000000)" }}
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
                            <svg width="20" height="14" viewBox="0 0 22 16" fill="none">
                                <path
                                    d="M3.5 8C4.59202 9.04403 7.54398 10.3978 13.5068 9.93754M1.25349 5.39919C2.77722 0.413397 8.08911 0.79692 10.9673 1.24436C14.2687 1.71311 20.8969 3.82675 20.9985 8.53129C21.1255 14.412 13.1894 15.3069 10.0784 14.9233C6.96748 14.5398 -0.46071 13.0696 1.25349 5.39919Z"
                                    stroke="currentColor"
                                    strokeWidth="1.5"
                                    strokeLinecap="round"
                                />
                            </svg>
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
                <div className="divide-y rounded-xl border bg-card">
                    <SettingRow
                        className="py-3"
                        icon={<SunMoon />}
                        title="配色"
                        description="候補ウィンドウ、入力モード表示、この設定アプリに使います"
                    >
                        {(label) => (
                            <Select value={theme} onValueChange={(value) => change({ theme: value })}>
                                <SelectTrigger {...label} className="w-56">
                                    <SelectValue />
                                </SelectTrigger>
                                <SelectContent>
                                    {THEMES.map((t) => (
                                        <SelectItem key={t.value} value={t.value}>
                                            {t.label}
                                        </SelectItem>
                                    ))}
                                </SelectContent>
                            </Select>
                        )}
                    </SettingRow>
                    <SettingRow
                        className="py-3"
                        icon={<Type />}
                        title="フォント"
                        description="候補と入力モード表示の書体です"
                    >
                        {(label) => (
                            <Select
                                value={selectValue}
                                onValueChange={(value) =>
                                    change({ font_family: value === BUNDLED_VALUE ? "" : value })
                                }
                            >
                                <SelectTrigger {...label} className="w-56">
                                    <SelectValue />
                                </SelectTrigger>
                                <SelectContent className="max-h-80">
                                    <SelectItem value={BUNDLED_VALUE}>IBM Plex Sans JP（同梱）</SelectItem>
                                    {options
                                        .filter((name) => name !== BUNDLED_FAMILY)
                                        .map((name) => (
                                            <SelectItem key={name} value={name}>
                                                {name}
                                            </SelectItem>
                                        ))}
                                </SelectContent>
                            </Select>
                        )}
                    </SettingRow>
                    <SettingRow
                        className="py-3"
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
                </div>
            </Section>
        </Page>
    );
};
