// アプリごとの入力モード（settings.json の `input.initial_mode`・`input.app_modes`）
import { useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import { AppWindow, FolderOpen, Plus, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { OptionSelect } from "@/components/option-select";
import { SettingCard, SettingRow, SubRow } from "@/components/page";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogTitle, DialogTrigger } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { describeError, type AppConfig } from "@/lib/config";

const MODES = [
    { value: "latin", label: "半角英数" },
    { value: "kana", label: "ひらがな" },
];

/** 選べるアプリ（src-tauri の apps）。`app` は exe の名前。 */
type AppEntry = { app: string; name: string; icon: string | null; running: boolean };

const sameApp = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

function AppIcon({ icon }: { icon: string | null | undefined }) {
    return icon ? (
        <img src={icon} alt="" className="size-6 flex-none" />
    ) : (
        <AppWindow aria-hidden className="size-6 flex-none text-muted-foreground" />
    );
}

/** アプリの名前と exe の名前。名前が分からなければ、exe の名前だけを出す。 */
function AppLabel({ app, name }: { app: string; name: string | undefined }) {
    return (
        <span className="min-w-0 flex-1 [overflow-wrap:anywhere]">
            <span className="block text-sm">{name ?? app}</span>
            {name && <span className="block text-xs text-muted-foreground">{app}</span>}
        </span>
    );
}

/** 「アプリを追加」。開いているアプリとインストール済みのアプリから選ぶ。 */
function AppPicker({
    apps,
    error,
    refresh,
    added,
    onPick,
    triggerRef,
}: {
    triggerRef: React.Ref<HTMLButtonElement>;
    apps: AppEntry[] | null;
    error: string | null;
    refresh: () => void;
    added: (app: string) => boolean;
    onPick: (entry: AppEntry) => void;
}) {
    const [open, setOpen] = useState(false);
    const [query, setQuery] = useState("");
    const [choosing, setChoosing] = useState(false);

    const pick = (entry: AppEntry) => {
        onPick(entry);
        setOpen(false);
    };
    const chooseFile = async () => {
        if (choosing) return;
        setChoosing(true);
        try {
            const entry = await invoke<AppEntry | null>("choose_app");
            if (entry) pick(entry);
        } catch (cause) {
            toast("アプリを選べませんでした", { description: describeError(cause) });
        } finally {
            setChoosing(false);
        }
    };

    const words = query.normalize("NFKC").toLowerCase().split(/\s+/).filter(Boolean);
    const found = (apps ?? []).filter((entry) => {
        const text = `${entry.name} ${entry.app}`.normalize("NFKC").toLowerCase();
        return words.every((word) => text.includes(word));
    });
    const groups = [
        { title: "開いているアプリ", entries: found.filter((entry) => entry.running) },
        { title: "インストール済みのアプリ", entries: found.filter((entry) => !entry.running) },
    ].filter((group) => group.entries.length > 0);

    return (
        <Dialog
            open={open}
            onOpenChange={(next) => {
                setOpen(next);
                if (next) {
                    setQuery("");
                    refresh();
                }
            }}
        >
            <DialogTrigger asChild>
                <Button ref={triggerRef} type="button" variant="secondary">
                    <Plus />
                    アプリを追加
                </Button>
            </DialogTrigger>
            <DialogContent
                className="gap-4"
                // 変換を取り消す Esc では閉じない
                onEscapeKeyDown={(event) => {
                    if (event.isComposing || event.keyCode === 229) event.preventDefault();
                }}
            >
                <div className="space-y-1">
                    <DialogTitle>アプリを選ぶ</DialogTitle>
                    <DialogDescription>
                        選んだアプリだけ、最初の入力モードを変えられます。
                    </DialogDescription>
                </div>
                <Input
                    aria-label="アプリを検索"
                    placeholder="アプリを検索"
                    value={query}
                    onChange={(event) => setQuery(event.target.value)}
                />
                <div className="h-80 min-h-0 overflow-y-auto rounded-md border p-1">
                    {groups.map((group) => (
                        <section key={group.title} aria-label={group.title}>
                            <h3 className="px-2 py-1.5 text-xs font-medium text-muted-foreground">{group.title}</h3>
                            {group.entries.map((entry) => (
                                <Button
                                    key={entry.app}
                                    type="button"
                                    variant="ghost"
                                    className="h-auto w-full justify-start gap-3 px-2 py-1.5 text-left font-normal whitespace-normal"
                                    disabled={added(entry.app)}
                                    onClick={() => pick(entry)}
                                >
                                    <AppIcon icon={entry.icon} />
                                    <AppLabel app={entry.app} name={entry.name} />
                                    {added(entry.app) && <span className="flex-none text-xs">追加済み</span>}
                                </Button>
                            ))}
                        </section>
                    ))}
                    {groups.length === 0 && (
                        <p role="status" className="p-3 text-sm text-muted-foreground">
                            {apps
                                ? "見つかりません。「ファイルから選ぶ」で、アプリの .exe を選べます。"
                                : error
                                  ? `アプリの一覧を読み込めませんでした（${error}）。「ファイルから選ぶ」を使ってください。`
                                  : "アプリを探しています…"}
                        </p>
                    )}
                </div>
                <div className="flex flex-wrap justify-between gap-2">
                    <Button
                        type="button"
                        variant="outline"
                        className="aria-disabled:opacity-50"
                        aria-disabled={choosing}
                        onClick={chooseFile}
                    >
                        <FolderOpen />
                        ファイルから選ぶ
                    </Button>
                    <Button type="button" variant="outline" onClick={() => setOpen(false)}>
                        キャンセル
                    </Button>
                </div>
            </DialogContent>
        </Dialog>
    );
}

export function AppModes({
    input,
    save,
}: {
    input: AppConfig["input"];
    save: (apply: (data: AppConfig) => void) => void;
}) {
    const [apps, setApps] = useState<AppEntry[] | null>(null);
    const [error, setError] = useState<string | null>(null);
    // 一覧に無いアプリ（ファイルから選んだもの）の名前とアイコン
    const [picked, setPicked] = useState<AppEntry[]>([]);

    const refresh = () => {
        setError(null);
        invoke<AppEntry[]>("list_apps")
            .then(setApps)
            .catch((cause) => setError(describeError(cause)));
    };
    // 指定済みのアプリの名前とアイコンを出す
    const hasRules = input.app_modes.length > 0;
    useEffect(() => {
        if (hasRules && !apps) refresh();
    }, [hasRules]);

    const change = (apply: (input: AppConfig["input"]) => Partial<AppConfig["input"]>) =>
        save((data) => {
            data.input = { ...data.input, ...apply(data.input) };
        });
    const without = (rules: AppConfig["input"]["app_modes"], name: string) =>
        rules.filter((rule) => !sameApp(rule.app, name));

    const add = (entry: AppEntry) => {
        setPicked((current) => [...current, entry]);
        // 既定と同じモードでは追加する意味がないので、もう一方にしておく
        change((current) => ({
            app_modes: current.app_modes.some((rule) => sameApp(rule.app, entry.app))
                ? current.app_modes
                : [
                      ...current.app_modes,
                      { app: entry.app, mode: current.initial_mode === "kana" ? "latin" : "kana" },
                  ],
        }));
    };

    const card = useRef<HTMLDivElement>(null);
    const addButton = useRef<HTMLButtonElement>(null);
    // 押したボタンは行ごと消えるので、次の行の同じボタンへ、無ければ「アプリを追加」へ移る
    const remove = (app: string, row: number) => {
        flushSync(() => change((current) => ({ app_modes: without(current.app_modes, app) })));
        const next = card.current?.querySelectorAll<HTMLElement>("[data-remove-app]")[row];
        (next ?? addButton.current)?.focus();
    };

    return (
        <SettingCard ref={card}>
            <SettingRow
                icon={<AppWindow />}
                title="最初の入力モード"
                description="アプリで最初に KuzuKey を使うときのモードです。切り替えた後は、アプリを閉じるまで、そのモードを保ちます"
            >
                {(label) => (
                    <OptionSelect
                        {...label}
                        className="w-36"
                        value={input.initial_mode}
                        options={MODES}
                        onValueChange={(value) => change(() => ({ initial_mode: value }))}
                    />
                )}
            </SettingRow>
            {input.app_modes.map((rule, row) => {
                const entry = [...(apps ?? []), ...picked].find((known) => sameApp(known.app, rule.app));
                const name = entry?.name ?? rule.app;
                return (
                    <SubRow key={rule.app} className="flex items-center gap-3">
                        <AppIcon icon={entry?.icon} />
                        <AppLabel app={rule.app} name={entry?.name} />
                        <OptionSelect
                            aria-label={`${name} の最初の入力モード`}
                            className="w-36"
                            value={rule.mode}
                            options={MODES}
                            onValueChange={(value) =>
                                change((current) => ({
                                    app_modes: current.app_modes.map((other) =>
                                        sameApp(other.app, rule.app) ? { ...other, mode: value } : other,
                                    ),
                                }))
                            }
                        />
                        <Button
                            variant="ghost"
                            size="icon"
                            aria-label={`${name} の指定を削除`}
                            data-remove-app
                            onClick={() => remove(rule.app, row)}
                        >
                            <Trash2 />
                        </Button>
                    </SubRow>
                );
            })}
            <SubRow className="flex flex-wrap items-center justify-between gap-3">
                <p className="min-w-32 flex-1 text-xs text-muted-foreground">アプリごとに別のモードを指定できます</p>
                <AppPicker
                    triggerRef={addButton}
                    apps={apps}
                    error={error}
                    refresh={refresh}
                    added={(app) => input.app_modes.some((rule) => sameApp(rule.app, app))}
                    onPick={add}
                />
            </SubRow>
        </SettingCard>
    );
}
