import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { OptionSelect } from "@/components/option-select";
import {
    AlertDialog,
    AlertDialogAction,
    AlertDialogCancel,
    AlertDialogContent,
    AlertDialogDescription,
    AlertDialogFooter,
    AlertDialogHeader,
    AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Card, LoadState, Page, Section } from "@/components/page";
import { DocumentWords } from "@/components/document-words";
import { DictionaryTransfer, type Word } from "@/components/dictionary-transfer";
import { describeError, enqueue } from "@/lib/config";

type Dictionary = { entries: Word[] };

const POS = [
    { value: "noun", label: "名詞" },
    { value: "proper-noun", label: "固有名詞" },
    { value: "person", label: "人名" },
    { value: "surname", label: "姓" },
    { value: "given-name", label: "名" },
    { value: "place", label: "地名" },
    { value: "organization", label: "組織" },
    { value: "short-reading", label: "短縮よみ" },
];

const posLabel = (value: string) => POS.find((p) => p.value === value)?.label ?? "名詞";

const EMPTY: Word = { reading: "", word: "", pos: "noun", comment: "" };

const same = (a: Word, b: Word) => a.reading === b.reading && a.word === b.word && a.pos === b.pos;

// 「元に戻す」で保存した一覧を、開いているページに知らせる（消した後でページを開き直した場合も）
const RESTORED = "kuzukey-dictionary-restored";
type Restored = CustomEvent<{ entries: Word[]; index: number }>;

const offerUndo = (title: string, description: string, word: Word, index: number, duration: number) =>
    toast(title, {
        description,
        duration,
        classNames: { description: "[overflow-wrap:anywhere]" },
        action: { label: "元に戻す", onClick: () => restore(word, index) },
    });

function restore(word: Word, index: number) {
    enqueue(async () => {
        try {
            const current = (await invoke<Dictionary>("get_user_dictionary")).entries;
            if (current.some((entry) => same(entry, word))) return;
            const next = [...current];
            next.splice(index, 0, word);
            const saved = await invoke<Dictionary>("save_user_dictionary", { dictionary: { entries: next } });
            window.dispatchEvent(new CustomEvent(RESTORED, { detail: { entries: saved.entries, index } }));
            toast("元に戻しました");
        } catch (error) {
            // 単語を失わないように、内容を示して、もう一度戻せるようにする（自動では消さない）
            offerUndo(
                "元に戻せませんでした",
                `読み「${word.reading}」、語句「${word.word}」。原因: ${describeError(error)}`,
                word,
                index,
                Infinity,
            );
        }
    });
}

// 読みの並べ替え。語が多い（10 万語まで）ので、比べるたびに作らない
const READING_ORDER = new Intl.Collator("ja");
// 一覧に一度に出す行。全部の行を作ると、語が多いときに画面が固まる
const PAGE_ROWS = 500;

export const UserDictionary = () => {
    const [entries, setEntries] = useState<Word[] | null>(null);
    const [loadError, setLoadError] = useState<string | null>(null);
    const [form, setForm] = useState<Word>(EMPTY);
    const [selected, setSelected] = useState<number | null>(null);
    // 入力途中の内容を破棄してよいか確かめている行
    const [discardTo, setDiscardTo] = useState<number | null>(null);
    const [filter, setFilter] = useState("");
    const [shownRows, setShownRows] = useState(PAGE_ROWS);
    // 入力欄の表示を先に更新し、一覧の絞り込みは後から追いかける（語が多いと 1 文字ごとに待たされる）
    const shownFilter = useDeferredValue(filter);
    // 保存済みの一覧。続けて操作しても、直前の保存結果を元にする
    const latest = useRef<Word[]>([]);
    const undoToasts = useRef<(string | number)[]>([]);
    const tbody = useRef<HTMLTableSectionElement>(null);

    const show = (next: Word[]) => {
        latest.current = next;
        setEntries(next);
    };

    const reload = useCallback(() => {
        setLoadError(null);
        invoke<Dictionary>("get_user_dictionary")
            .then((dictionary) => show(dictionary.entries))
            .catch((error) => setLoadError(describeError(error)));
    }, []);

    useEffect(reload, [reload]);

    // 削除の直後の「元に戻す」は、このページを開いている間だけ出す
    useEffect(() => () => undoToasts.current.forEach((id) => toast.dismiss(id)), []);

    useEffect(() => {
        const onRestored = (event: Event) => {
            const { entries, index } = (event as Restored).detail;
            show(entries);
            setSelected((value) => (value !== null && value >= index ? value + 1 : value));
        };
        window.addEventListener(RESTORED, onRestored);
        return () => window.removeEventListener(RESTORED, onRestored);
    }, []);

    // 一覧の並びは、読みの順。並べ替えは辞書が変わったときだけにして、絞り込みでは並べ直さない
    const sorted = useMemo(
        () =>
            (entries ?? [])
                .map((entry, index) => ({ entry, index }))
                // 照合順の比較は遅いので、先に文字コード順へ寄せて比較の回数を減らす（10 万語で約 3 分の 1 の時間）
                .sort((a, b) => (a.entry.reading < b.entry.reading ? -1 : a.entry.reading > b.entry.reading ? 1 : 0))
                .sort((a, b) => READING_ORDER.compare(a.entry.reading, b.entry.reading)),
        [entries],
    );
    const rows = useMemo(
        () =>
            shownFilter === ""
                ? sorted
                : sorted.filter(
                      ({ entry }) =>
                          entry.reading.includes(shownFilter) ||
                          entry.word.includes(shownFilter) ||
                          entry.comment.includes(shownFilter),
                  ),
        [sorted, shownFilter],
    );
    const visibleRows = rows.length > shownRows ? rows.slice(0, shownRows) : rows;

    if (entries === null) {
        return (
            <Page>
                <LoadState what="ユーザー辞書" error={loadError} reload={reload} />
            </Page>
        );
    }

    const persist = async (next: Word[]) => {
        try {
            const saved = await invoke<Dictionary>("save_user_dictionary", { dictionary: { entries: next } });
            show(saved.entries);
            return true;
        } catch (error) {
            toast("ユーザー辞書を保存できませんでした", { description: describeError(error) });
            return false;
        }
    };

    const open = (index: number) => {
        setSelected(index);
        setForm(latest.current[index]);
    };

    const reset = () => {
        setSelected(null);
        setForm(EMPTY);
    };

    const select = (index: number) => {
        if (index === selected) return;
        const base = selected === null ? EMPTY : entries[selected];
        if (same(form, base) && form.comment === base.comment) open(index);
        else setDiscardTo(index);
    };

    // 入力を確かめて、整えた語を返す（読みのカタカナはひらがなになる）
    const checked = async (): Promise<Word | null> => {
        try {
            return await invoke<Word>("check_user_word", { word: form });
        } catch (error) {
            toast("この内容では登録できません", { description: describeError(error) });
            return null;
        }
    };

    // フォームの送信。行を選んでいれば更新、そうでなければ登録
    const submit = (event: React.FormEvent) => {
        event.preventDefault();
        const target = selected === null ? null : entries[selected];
        enqueue(async () => {
            const word = await checked();
            if (!word) return;
            const current = latest.current;
            const index = target ? current.findIndex((entry) => same(entry, target)) : -1;
            if (current.some((entry, i) => i !== index && same(entry, word))) {
                toast("すでに登録されています");
                return;
            }
            const next = index < 0 ? [...current, word] : current.map((entry, i) => (i === index ? word : entry));
            if (await persist(next)) {
                toast(index < 0 ? "登録しました" : "更新しました");
                reset();
            }
        });
    };

    // `row` は、キーで消したときの表示上の位置。消した後、同じ位置の行にフォーカスを移す
    const remove = (target: Word, row?: number) =>
        enqueue(async () => {
            const current = latest.current;
            const index = current.findIndex((entry) => same(entry, target));
            if (index < 0) return;
            if (!(await persist(current.filter((_, i) => i !== index)))) return;
            setSelected((value) => {
                if (value === index) setForm(EMPTY);
                if (value === null || value === index) return null;
                return value > index ? value - 1 : value;
            });
            const word = [...target.word];
            undoToasts.current.push(
                offerUndo(
                    "削除しました",
                    word.length > 20 ? `${word.slice(0, 20).join("")}…` : target.word,
                    target,
                    index,
                    10000,
                ),
            );
            if (row !== undefined) {
                requestAnimationFrame(() => {
                    const remaining = tbody.current?.querySelectorAll<HTMLElement>("tr[tabindex]");
                    if (remaining?.length) remaining[Math.min(row, remaining.length - 1)].focus();
                });
            }
        });

    const field = (label: string, children: React.ReactNode) => (
        <label className="space-y-1">
            <span className="text-xs text-muted-foreground">{label}</span>
            {children}
        </label>
    );

    return (
        <Page>
            <Section title="単語の登録">
                <Card asChild className="space-y-4 p-4">
                    <form
                        onSubmit={submit}
                        onKeyDown={(event) => {
                            // 変換を確定する Enter と、押し続けた Enter では送信しない
                            if (
                                event.key === "Enter" &&
                                (event.nativeEvent.isComposing || event.keyCode === 229 || event.repeat)
                            ) {
                                event.preventDefault();
                            }
                        }}
                    >
                        <div className="grid grid-cols-2 gap-4">
                            {field(
                                "読み（ひらがな。中黒「・」も可）",
                                <Input value={form.reading} onChange={(e) => setForm({ ...form, reading: e.target.value })} />,
                            )}
                            {field(
                                "語句",
                                <Input value={form.word} onChange={(e) => setForm({ ...form, word: e.target.value })} />,
                            )}
                            {field(
                                "品詞",
                                <OptionSelect
                                    className="w-full"
                                    value={form.pos}
                                    options={POS}
                                    onValueChange={(pos) => setForm({ ...form, pos })}
                                />,
                            )}
                            {field(
                                "ユーザー コメント",
                                <Input value={form.comment} onChange={(e) => setForm({ ...form, comment: e.target.value })} />,
                            )}
                        </div>
                        <div className="flex flex-wrap items-center gap-2">
                            <Button type="submit">{selected === null ? "登録" : "更新"}</Button>
                            {selected !== null && (
                                <>
                                    <Button type="button" variant="secondary" onClick={() => remove(entries[selected])}>
                                        削除
                                    </Button>
                                    <Button type="button" variant="ghost" onClick={reset}>
                                        選択を解除
                                    </Button>
                                </>
                            )}
                            <p className="text-xs text-muted-foreground">
                                短縮よみは、読みを入力すると語句に置き換わります
                            </p>
                        </div>
                    </form>
                </Card>
            </Section>
            <Section
                title={`単語の一覧（総数: ${entries.length} 個）`}
                actions={
                    <div className="flex gap-2">
                        <DocumentWords onAdded={show} />
                        <DictionaryTransfer count={entries.length} onImported={show} />
                    </div>
                }
            >
                <div className="flex items-center justify-between gap-3">
                    <p className="text-xs text-muted-foreground">行を選ぶと編集、Delete キーで削除します</p>
                    <label className="flex flex-none items-center gap-2 text-xs text-muted-foreground">
                        絞り込み
                        <Input
                            className="w-44 text-foreground"
                            value={filter}
                            onChange={(e) => {
                                setFilter(e.target.value);
                                setShownRows(PAGE_ROWS);
                            }}
                        />
                    </label>
                </div>
                <Card className="max-h-[420px] overflow-auto">
                    <table className="w-full table-fixed text-sm [overflow-wrap:anywhere]">
                        <thead className="sticky top-0 bg-card text-left text-xs text-muted-foreground">
                            <tr className="border-b">
                                <th className="px-3 py-2 font-medium">読み</th>
                                <th className="px-3 py-2 font-medium">語句</th>
                                <th className="w-24 px-3 py-2 font-medium">品詞</th>
                                <th className="px-3 py-2 font-medium">ユーザー コメント</th>
                            </tr>
                        </thead>
                        <tbody ref={tbody}>
                            {visibleRows.map(({ entry, index }, row) => (
                                <tr
                                    key={`${entry.reading}\u0000${entry.word}\u0000${entry.pos}`}
                                    tabIndex={0}
                                    aria-current={selected === index ? "true" : undefined}
                                    className={
                                        "cursor-pointer border-b align-top last:border-b-0 focus-visible:-outline-offset-2! " +
                                        (selected === index
                                            ? "bg-primary text-primary-foreground focus-visible:outline-primary-foreground!"
                                            : "hover:bg-accent")
                                    }
                                    onClick={() => select(index)}
                                    onKeyDown={(e) => {
                                        if (e.key === "Enter" || e.key === " ") {
                                            e.preventDefault();
                                            select(index);
                                        } else if (e.key === "Delete") {
                                            e.preventDefault();
                                            // 押し続けで、次々に消さない
                                            if (!e.repeat) remove(entry, row);
                                        }
                                    }}
                                >
                                    <td className="px-3 py-2">{entry.reading}</td>
                                    <td className="px-3 py-2">{entry.word}</td>
                                    <td className="px-3 py-2">{posLabel(entry.pos)}</td>
                                    <td className="px-3 py-2">{entry.comment}</td>
                                </tr>
                            ))}
                            {rows.length === 0 && (
                                <tr>
                                    <td colSpan={4} className="px-4 py-6 text-center text-muted-foreground">
                                        {entries.length === 0
                                            ? "登録されている単語はありません"
                                            : `該当する単語はありません（全 ${entries.length} 語）`}
                                    </td>
                                </tr>
                            )}
                        </tbody>
                    </table>
                    {rows.length > visibleRows.length && (
                        <div className="flex items-center justify-center gap-3 border-t p-3 text-xs text-muted-foreground">
                            <span>
                                {rows.length} 語のうち {visibleRows.length} 語を表示しています
                            </span>
                            <Button
                                type="button"
                                variant="secondary"
                                size="sm"
                                onClick={() => setShownRows((count) => count + PAGE_ROWS)}
                            >
                                さらに {Math.min(PAGE_ROWS, rows.length - visibleRows.length)} 語を表示
                            </Button>
                        </div>
                    )}
                </Card>
            </Section>
            <AlertDialog open={discardTo !== null} onOpenChange={(value) => value || setDiscardTo(null)}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>入力中の内容を破棄しますか？</AlertDialogTitle>
                        <AlertDialogDescription>
                            まだ保存していない入力内容は消えて、選んだ単語の内容に切り替わります。
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel>入力を続ける</AlertDialogCancel>
                        <AlertDialogAction onClick={() => discardTo !== null && open(discardTo)}>
                            破棄して切り替える
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </Page>
    );
};
