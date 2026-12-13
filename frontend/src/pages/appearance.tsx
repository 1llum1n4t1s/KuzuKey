import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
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

// 設定ファイルでは、同梱の IBM Plex Sans JP を空文字で表す（Select は空の値を持てないので、画面では別の値に置き換える）
const BUNDLED_FAMILY = "IBM Plex Sans JP";
const BUNDLED_VALUE = "__bundled__";
const DEFAULT_SIZE = 14;
// ui.exe が受け付ける名前（crates/shared の AppearanceConfig::sanitized と同じ条件）。それ以外は選べても使われない
const usableFontName = (name: string) =>
    [...name].length <= 100 && !/[\u0000-\u001f\u007f-\u009f"\\'<>;{}]/.test(name);
const THEMES = [
    { value: "auto", label: "自動（Windows の設定に合わせる）" },
    { value: "light", label: "ライト" },
    { value: "dark", label: "ダーク" },
];
const MIN_SIZE = 8;
const MAX_SIZE = 48;

const clampSize = (size: number) =>
    Math.min(MAX_SIZE, Math.max(MIN_SIZE, Math.round(size)));

export const Appearance = () => {
    const [family, setFamily] = useState("");
    const [theme, setTheme] = useState("auto");
    const windowTheme = useTheme();
    const [size, setSize] = useState(DEFAULT_SIZE);
    const [sizeText, setSizeText] = useState(String(DEFAULT_SIZE));
    const [fonts, setFonts] = useState<string[]>([]);

    useEffect(() => {
        invoke<any>("get_config")
            .then((data) => {
                const appearance = data.appearance ?? {};
                setFamily(appearance.font_family ?? "");
                setTheme(THEMES.some((t) => t.value === appearance.theme) ? appearance.theme : "auto");
                const loadedSize = clampSize(Number(appearance.font_size ?? DEFAULT_SIZE));
                setSize(loadedSize);
                setSizeText(String(loadedSize));
            })
            .catch(() => {
                // 読めなければ既定値のまま
            })
            .finally(() => {
            });

        invoke<string[]>("list_fonts").then((names) => setFonts(names.filter(usableFontName))).catch(() => setFonts([]));

        // 同梱フォントは、このアプリにも入っていないので、インストール先から読んでプレビューに使う
        Promise.all(
            [
                ["IBMPlexSansJP-Regular.woff2", "400"],
                ["IBMPlexSansJP-Bold.woff2", "700"],
            ].map(async ([name, weight]) => {
                const bytes = await invoke<ArrayBuffer>("bundled_font", { name });
                const face = new FontFace(BUNDLED_FAMILY, bytes, { weight });
                await face.load();
                document.fonts.add(face);
            }),
        )
            .catch(() => {
                // 同梱フォントが無いとき（開発中など）は、プレビューがシステムのフォントになる
            });
    }, []);

    const save = async (next: { font_family?: string; font_size?: number; theme?: string }) => {
        try {
            const data = await invoke<any>("get_config");
            data.appearance = { ...(data.appearance ?? {}), ...next };
            await invoke("update_config", { newConfig: data });
        } catch (error) {
            toast("設定の更新に失敗しました");
        }
    };

    const handleThemeChange = (value: string) => {
        setTheme(value);
        windowTheme.setTheme(value as Theme);
        save({ theme: value });
    };

    const handleFamilyChange = (value: string) => {
        const next = value === BUNDLED_VALUE ? "" : value;
        setFamily(next);
        save({ font_family: next });
    };

    // 入力の途中（空・範囲外）では保存せず、確定したときに範囲へ丸めて保存する
    const commitSize = () => {
        const parsed = Number(sizeText);
        const next = Number.isFinite(parsed) && sizeText.trim() !== "" ? clampSize(parsed) : size;
        setSize(next);
        setSizeText(String(next));
        if (next !== size) {
            save({ font_size: next });
        }
    };

    const selectValue = family === "" ? BUNDLED_VALUE : family;
    const options = family !== "" && !fonts.includes(family) ? [family, ...fonts] : fonts;
    const previewFamily = family === "" ? `"${BUNDLED_FAMILY}"` : `"${family}", "${BUNDLED_FAMILY}"`;
    const previewStyle = {
        fontFamily: `${previewFamily}, "Yu Gothic UI", "Meiryo UI", sans-serif`,
        fontSize: `${size}px`,
    };

    return (
        <div className="space-y-8">
            <section className="space-y-2">
                <h1 className="text-sm font-bold text-foreground">プレビュー</h1>
                <div className="flex items-start gap-x-4 pb-4">
                    <div className="kz-preview flex items-start gap-x-4 rounded-lg p-4" data-theme={theme} style={{ backgroundColor: "light-dark(#F2F2F7, #000000)" }}>
                        <div className="kz-preview-surface" style={previewStyle}>
                            <ol className="kz-preview-list">
                                <li data-selected>今日はいい天気ですね</li>
                                <li>今日は良い天気ですね</li>
                                <li>きょうはいいてんきですね</li>
                            </ol>
                        </div>
                        <div className="kz-preview-surface w-16 h-16 flex items-center justify-center" style={{ ...previewStyle, fontSize: "26px" }}>
                            あ
                        </div>
                    </div>
                </div>
            </section>
            <section className="space-y-2">
                <h1 className="text-sm font-bold text-foreground">テーマ</h1>
                <div className="flex items-center space-x-4 rounded-xl border bg-card p-4">
                    <SunMoon />
                    <div className="flex-1 space-y-1">
                        <p className="text-sm font-medium leading-none">
                            配色
                        </p>
                        <p className="text-xs text-muted-foreground">
                            候補ウィンドウと入力モードの表示の配色です。既定は自動です
                        </p>
                    </div>
                    <Select value={theme} onValueChange={handleThemeChange}>
                        <SelectTrigger className="w-64">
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
                </div>
            </section>
            <section className="space-y-2">
                <h1 className="text-sm font-bold text-foreground">フォント</h1>
                <div className="flex items-center space-x-4 rounded-xl border bg-card p-4">
                    <Type />
                    <div className="flex-1 space-y-1">
                        <p className="text-sm font-medium leading-none">
                            フォント
                        </p>
                        <p className="text-xs text-muted-foreground">
                            候補ウィンドウと入力モードの表示に使います。既定は同梱の IBM Plex Sans JP です
                        </p>
                    </div>
                    <Select value={selectValue} onValueChange={handleFamilyChange}>
                        <SelectTrigger className="w-64">
                            <SelectValue />
                        </SelectTrigger>
                        <SelectContent className="max-h-80">
                            <SelectItem value={BUNDLED_VALUE}>IBM Plex Sans JP（同梱・既定）</SelectItem>
                            {options
                                .filter((name) => name !== BUNDLED_FAMILY)
                                .map((name) => (
                                    <SelectItem key={name} value={name}>
                                        {name}
                                    </SelectItem>
                                ))}
                        </SelectContent>
                    </Select>
                </div>
                <div className="flex items-center space-x-4 rounded-xl border bg-card p-4">
                    <ALargeSmall />
                    <div className="flex-1 space-y-1">
                        <p className="text-sm font-medium leading-none">
                            文字の大きさ
                        </p>
                        <p className="text-xs text-muted-foreground">
                            候補の文字の大きさです（{MIN_SIZE}〜{MAX_SIZE}、既定は {DEFAULT_SIZE}）
                        </p>
                    </div>
                    <Input
                        type="number"
                        className="w-24"
                        min={MIN_SIZE}
                        max={MAX_SIZE}
                        step={1}
                        value={sizeText}
                        onChange={(event) => setSizeText(event.target.value)}
                        onBlur={commitSize}
                        onKeyDown={(event) => {
                            if (event.key === "Enter") commitSize();
                        }}
                    />
                </div>
            </section>
        </div>
    );
};
