// 設定ファイル（crates/shared の AppConfig）の読み書き
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";

export type KeyConfig = {
    template: string;
    custom: boolean;
    muhenkan: string;
    henkan: string;
    ctrl_space: string;
    shift_space: string;
    space_width: string;
    number_width: string;
    rewrite: string;
};

export type AppConfig = {
    version: string;
    zenzai: { enable: boolean; profile: string; backend: string };
    appearance: { font_family: string; font_size: number; theme: string; bold: boolean; show_gloss: boolean };
    keys: KeyConfig;
    input: {
        live_conversion: boolean;
        roman_recovery: boolean;
        typo_correction: boolean;
        proofreading: boolean;
        initial_mode: string;
        app_modes: { app: string; mode: string }[];
    };
    candidates: {
        hiragana: boolean;
        katakana: boolean;
        half_katakana: boolean;
        romaji: boolean;
        charset: string;
        prediction: boolean;
        number_width: string;
    };
    learning: { enable: boolean; threshold: number; record_corrections: boolean };
    update: { auto_update: boolean };
    dictionary_sync: { enable: boolean; folder: string; drive_account: string; drive_connection: string };
    rewrite: { enable: boolean; selection_button: boolean; translate_to: string };
};

/** 項目をまとめた節（`version` 以外）。 */
type ConfigSection = Exclude<keyof AppConfig, "version">;

export const describeError = (error: unknown) =>
    typeof error === "string" ? error : error instanceof Error ? error.message : String(error);

// 読み書きは順に行う。重なると、古い設定を読んだ保存が、先の保存を上書きする。
let queue: Promise<unknown> = Promise.resolve();

export function enqueue<T>(task: () => Promise<T>): Promise<T> {
    const run = queue.then(task);
    queue = run.catch(() => {});
    return run;
}

let failedSaves = 0;

/** これまでに保存できなかった回数。窓を閉じる間の失敗を知るのに使う。 */
export const failedSaveCount = () => failedSaves;

/**
 * 設定を読み、項目ごとに保存する。`config` は読み込めるまで null。
 * 保存できなかった項目は、保存済みの値に戻る。
 */
export function useConfig() {
    const [config, setConfig] = useState<AppConfig | null>(null);
    const [error, setError] = useState<string | null>(null);
    const saved = useRef<AppConfig | null>(null);
    const pending = useRef(0);

    const reload = useCallback(() => {
        setError(null);
        enqueue(() => invoke<AppConfig>("get_config"))
            .then((data) => {
                saved.current = data;
                setConfig(data);
            })
            .catch((cause) => setError(describeError(cause)));
    }, []);

    useEffect(reload, [reload]);

    const save = useCallback(async (apply: (data: AppConfig) => void) => {
        setConfig((current) => {
            if (!current) return current;
            const next = structuredClone(current);
            apply(next);
            return next;
        });
        pending.current += 1;
        try {
            await enqueue(async () => {
                const data = await invoke<AppConfig>("get_config");
                apply(data);
                await invoke("update_config", { newConfig: data });
                saved.current = data;
            });
            return true;
        } catch (cause) {
            failedSaves += 1;
            toast("設定を保存できませんでした", {
                description: `原因: ${describeError(cause)}。%APPDATA%\\KuzuKey の設定ファイルに書き込めるか確かめて、もう一度変更してください。`,
            });
            return false;
        } finally {
            pending.current -= 1;
            if (pending.current === 0) setConfig(saved.current);
        }
    }, []);

    /** 1 つの節の項目を保存する。 */
    const change = useCallback(
        <K extends ConfigSection>(section: K, value: Partial<AppConfig[K]>) =>
            save((data) => {
                data[section] = { ...data[section], ...value };
            }),
        [save],
    );

    return { config, error, reload, save, change };
}
