import { useCallback, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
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
import { DictionarySync } from "@/components/dictionary-sync";
import { describeError, enqueue } from "@/lib/config";
import { focusMain } from "@/lib/utils";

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

const rowKey = (word: Word) => `${word.reading}\u0000${word.word}\u0000${word.pos}`;

// Tab で止まる行は 1 つにする（全部の行で止まると、下の操作まで何百回も押すことになる）
function tabStopKey(rows: { entry: Word }[], focused: string | null, selected: Word | null) {
    const keys = rows.map(({ entry }) => rowKey(entry));
    const wanted = [focused, selected && rowKey(selected)];
    return wanted.find((key) => key !== null && keys.includes(key)) ?? keys[0];
}

const ROW_MOVES: Record<string, (row: Element) => Element | null> = {
    ArrowUp: (row) => row.previousElementSibling,
    ArrowDown: (row) => row.nextElementSibling,
    Home: (row) => row.parentElement!.firstElementChild,
    End: (row) => row.parentElement!.lastElementChild,
};

// ↑↓・Home・End で行を移る。それ以外のキーは false
function moveRow(event: React.KeyboardEvent<HTMLTableRowElement>) {
    const move = ROW_MOVES[event.key];
    if (!move || event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return false;
    event.preventDefault();
    const next = move(event.currentTarget) as HTMLElement | null;
    next?.focus();
    next?.scrollIntoView({ block: "nearest" });
    return true;
}

// 辞書の編集は、1 語ずつの操作として server 側の保存に渡す（一覧を丸ごと保存すると、同期で
// 取り込んだ語を古い一覧で上書きして消してしまう）。

// 「元に戻す」で保存した一覧を、開いているページに知らせる（消した後でページを開き直した場合も）
const RESTORED = "kuzukey-dictionary-restored";
type Restored = CustomEvent<{ entries: Word[] }>;

const ALREADY_REGISTERED = "すでに登録されています";

const offerUndo = (title: string, description: string, word: Word, duration: number) =>
    toast(title, {
        description,
        duration,
        classNames: { description: "[overflow-wrap:anywhere]" },
        action: {
            label: "元に戻す",
            onClick: () => {
                // 通知はボタンごと消える
                focusMain();
                restore(word);
            },
        },
    });

function restore(word: Word) {
    enqueue(async () => {
        try {
            const saved = await invoke<Dictionary>("edit_user_dictionary", { add: word });
            window.dispatchEvent(new CustomEvent(RESTORED, { detail: { entries: saved.entries } }));
            toast("元に戻しました");
        } catch (error) {
            // すでに同じ語があれば、戻す必要はない
            if (describeError(error) === ALREADY_REGISTERED) return;
            // 単語を失わないように、内容を示して、もう一度戻せるようにする（自動では消さない）
            offerUndo(
                "元に戻せませんでした",
                `読み「${word.reading}」、語句「${word.word}」。原因: ${describeError(error)}`,
                word,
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
    // 選んだ行は、位置でなく語（読み・語句・品詞）で覚える。同期で一覧が入れ替わっても、同じ語を指す
    const [selected, setSelected] = useState<Word | null>(null);
    // 入力途中の内容を破棄してよいか確かめている行
    const [discardTo, setDiscardTo] = useState<Word | null>(null);
    // 一覧で最後にフォーカスした行
    const [focusedRow, setFocusedRow] = useState<string | null>(null);
    // 保存の応答を待った後に、入力欄の今の内容を確かめる
    const latestForm = useRef(form);
    latestForm.current = form;
    const latestSelected = useRef(selected);
    latestSelected.current = selected;
    const [filter, setFilter] = useState("");
    const [shownRows, setShownRows] = useState(PAGE_ROWS);
    // 入力欄の表示を先に更新し、一覧の絞り込みは後から追いかける（語が多いと 1 文字ごとに待たされる）
    const shownFilter = useDeferredValue(filter);
    const undoToasts = useRef<(string | number)[]>([]);
    const tbody = useRef<HTMLTableSectionElement>(null);
    const readingInput = useRef<HTMLInputElement>(null);
    // 削除を保存した後の行き先。`row` は Delete キーで消した行の位置
    const afterRemove = useRef<{ row: number | undefined } | null>(null);
    // 「破棄して切り替える」で閉じた
    const switched = useRef(false);
    // 最後に読んだ user_dictionary.json の更新時刻。窓に戻ったときに、変わっていれば読み直す
    const lastModified = useRef<string | null>(null);

    const show = (next: Word[]) => setEntries(next);

    const reload = useCallback(() => {
        setLoadError(null);
        invoke<string>("user_dictionary_modified")
            .catch(() => null)
            .then((modified) =>
                invoke<Dictionary>("get_user_dictionary").then((dictionary) => {
                    lastModified.current = modified;
                    show(dictionary.entries);
                }),
            )
            .catch((error) => setLoadError(describeError(error)));
    }, []);

    useEffect(reload, [reload]);

    // 窓に戻ったとき、ほかの PC との同期で辞書のファイルが変わっていれば、一覧を読み直す
    // 同期が終わったときにも、同じ確かめ方で読み直す（DictionarySync から呼ばれる）
    const refreshIfChanged = useCallback(
        () =>
            enqueue(async () => {
                const modified = await invoke<string>("user_dictionary_modified");
                if (modified === lastModified.current) return;
                const dictionary = await invoke<Dictionary>("get_user_dictionary");
                lastModified.current = modified;
                show(dictionary.entries);
            }).catch(() => {}),
        [],
    );

    useEffect(() => {
        window.addEventListener("focus", refreshIfChanged);
        return () => window.removeEventListener("focus", refreshIfChanged);
    }, [refreshIfChanged]);

    // 削除の後のフォーカス。一覧の描画が確定してから移す
    useLayoutEffect(() => {
        const removed = afterRemove.current;
        if (!removed) return;
        afterRemove.current = null;
        // 移すのは、消えた行や「削除」ボタンと一緒にフォーカスが消えたときだけ。保存を待つ間に
        // 利用者が別の場所へ移っていたら奪わない（行へ引き戻すと、次の Delete で別の語が消える）
        if (document.activeElement !== document.body) return;
        if (removed.row === undefined) {
            readingInput.current?.focus();
            return;
        }
        const remaining = tbody.current?.querySelectorAll<HTMLElement>("tr[tabindex]");
        if (remaining?.length) remaining[Math.min(removed.row, remaining.length - 1)].focus();
        else readingInput.current?.focus();
    }, [entries]);

    // 削除の直後の「元に戻す」は、このページを開いている間だけ出す
    useEffect(() => () => undoToasts.current.forEach((id) => toast.dismiss(id)), []);

    useEffect(() => {
        const onRestored = (event: Event) => show((event as Restored).detail.entries);
        window.addEventListener(RESTORED, onRestored);
        return () => window.removeEventListener(RESTORED, onRestored);
    }, []);

    // 選んでいた語が、同期で消えていたら、選択を外す（入力欄の内容は残す）
    useEffect(() => {
        if (entries && selected && !entries.some((entry) => same(entry, selected))) setSelected(null);
    }, [entries, selected]);

    // 一覧の並びは、読みの順。並べ替えは辞書が変わったときだけにして、絞り込みでは並べ直さない
    const sorted = useMemo(
        () =>
            (entries ?? [])
                .map((entry) => ({ entry }))
                // 照合順の比較は遅いので、先に文字コード順へ寄せて比較の回数を減らす（10 万語で約 3 分の 1 の時間）
                .sort((a, b) => (a.entry.reading < b.entry.reading ? -1 : a.entry.reading > b.entry.reading ? 1 : 0))
                .sort((a, b) => READING_ORDER.compare(a.entry.reading, b.entry.reading)),
        [entries],
    );
    const term = shownFilter.trim();
    const rows = useMemo(
        () =>
            term === ""
                ? sorted
                : sorted.filter(
                      ({ entry }) =>
                          entry.reading.includes(term) || entry.word.includes(term) || entry.comment.includes(term),
                  ),
        [sorted, term],
    );
    const visibleRows = rows.length > shownRows ? rows.slice(0, shownRows) : rows;
    const tabStop = tabStopKey(visibleRows, focusedRow, selected);

    if (entries === null) {
        return (
            <Page>
                <LoadState what="ユーザー辞書" error={loadError} reload={reload} />
            </Page>
        );
    }

    // 1 つの操作として保存する。`remove` の語を消し、`add` の語を足す（更新は両方）。
    // `onSaved` は一覧の更新と同じ描画にまとめる（先に一覧だけ描くと、消えた語の選択が外されてしまう）
    const persist = async (remove: Word | null, add: Word | null, onSaved: () => void) => {
        try {
            const saved = await invoke<Dictionary>("edit_user_dictionary", {
                remove: remove ?? undefined,
                add: add ?? undefined,
            });
            onSaved();
            show(saved.entries);
            return true;
        } catch (error) {
            const reason = describeError(error);
            if (reason === ALREADY_REGISTERED) toast(reason);
            else toast("ユーザー辞書を保存できませんでした", { description: reason });
            return false;
        }
    };

    const open = (word: Word) => {
        setSelected(word);
        setForm(word);
    };

    const reset = () => {
        setSelected(null);
        setForm(EMPTY);
    };

    const select = (word: Word) => {
        if (selected && same(word, selected)) return;
        const base = selected === null ? EMPTY : (entries.find((entry) => same(entry, selected)) ?? selected);
        if (same(form, base) && form.comment === base.comment) open(word);
        else setDiscardTo(word);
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
        const target = selected;
        const sent = form;
        enqueue(async () => {
            const word = await checked();
            if (!word) return;
            await persist(target, word, () => {
                toast(target ? "更新しました" : "登録しました");
                // 応答を待つ間に打った内容や選び直した行は消さない（行を選び直すと入力欄も入れ替わる）。
                // 更新中の行に打ち足していたら、保存した語を選んだままにする
                if (latestForm.current === sent) reset();
                else if (target) setSelected((value) => (value === target ? word : value));
            });
        });
    };

    // `row` は、キーで消したときの表示上の位置。消した後、同じ位置の行にフォーカスを移す
    const remove = (target: Word, row?: number) =>
        enqueue(async () => {
            const removed = await persist(target, null, () => {
                const current = latestSelected.current;
                if (current && same(current, target)) reset();
                afterRemove.current = { row };
            });
            if (!removed) return;
            const word = [...target.word];
            undoToasts.current.push(
                offerUndo(
                    "削除しました",
                    word.length > 20 ? `${word.slice(0, 20).join("")}…` : target.word,
                    target,
                    10000,
                ),
            );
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
                                <Input
                                    ref={readingInput}
                                    value={form.reading}
                                    onChange={(e) => setForm({ ...form, reading: e.target.value })}
                                />,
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
                                    <Button type="button" variant="secondary" onClick={() => remove(selected)}>
                                        削除
                                    </Button>
                                    <Button
                                        type="button"
                                        variant="ghost"
                                        onClick={() => {
                                            reset();
                                            readingInput.current?.focus();
                                        }}
                                    >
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
                    <div className="flex flex-wrap gap-2">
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
                {/* scroll-pt は、キーで移った行が固定の見出しの下に隠れないようにする */}
                <Card className="max-h-[420px] overflow-auto scroll-pt-9">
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
                            {visibleRows.map(({ entry }, row) => (
                                <tr
                                    key={rowKey(entry)}
                                    tabIndex={rowKey(entry) === tabStop ? 0 : -1}
                                    onFocus={() => setFocusedRow(rowKey(entry))}
                                    aria-current={selected && same(selected, entry) ? "true" : undefined}
                                    className={
                                        "cursor-pointer border-b align-top last:border-b-0 focus-visible:-outline-offset-2! " +
                                        (selected && same(selected, entry)
                                            ? "bg-primary text-primary-foreground focus-visible:outline-primary-foreground!"
                                            : "hover:bg-accent")
                                    }
                                    onClick={() => select(entry)}
                                    onKeyDown={(e) => {
                                        if (moveRow(e)) return;
                                        if (e.key === "Enter" || e.key === " ") {
                                            e.preventDefault();
                                            select(entry);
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
                                onClick={() => {
                                    const first = visibleRows.length;
                                    flushSync(() => setShownRows((count) => count + PAGE_ROWS));
                                    // 新しく出た最初の行へ移る（全部出すと、このボタンは消える）
                                    tbody.current?.querySelectorAll<HTMLElement>("tr[tabindex]")[first]?.focus();
                                }}
                            >
                                さらに {Math.min(PAGE_ROWS, rows.length - visibleRows.length)} 語を表示
                            </Button>
                        </div>
                    )}
                </Card>
            </Section>
            <DictionarySync onSynced={refreshIfChanged} />
            <AlertDialog open={discardTo !== null} onOpenChange={(value) => value || setDiscardTo(null)}>
                <AlertDialogContent
                    // 行を切り替えたら入力欄へ。やめたときは、元の行へ戻る
                    onCloseAutoFocus={(event) => {
                        if (!switched.current) return;
                        switched.current = false;
                        event.preventDefault();
                        readingInput.current?.focus();
                    }}
                >
                    <AlertDialogHeader>
                        <AlertDialogTitle>入力中の内容を破棄しますか？</AlertDialogTitle>
                        <AlertDialogDescription>
                            まだ保存していない入力内容は消えて、選んだ単語の内容に切り替わります。
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel>入力を続ける</AlertDialogCancel>
                        <AlertDialogAction
                            onClick={() => {
                                if (discardTo === null) return;
                                switched.current = true;
                                open(discardTo);
                            }}
                        >
                            破棄して切り替える
                        </AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </Page>
    );
};
