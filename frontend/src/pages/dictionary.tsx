import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from "@/components/ui/select";

type Word = { reading: string; word: string; pos: string; comment: string };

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

export const UserDictionary = () => {
    const [entries, setEntries] = useState<Word[]>([]);
    const [loaded, setLoaded] = useState(false);
    const [form, setForm] = useState<Word>(EMPTY);
    const [selected, setSelected] = useState<number | null>(null);
    const [filter, setFilter] = useState("");

    useEffect(() => {
        invoke<{ entries: Word[] }>("get_user_dictionary")
            .then((dictionary) => {
                setEntries(dictionary.entries);
                setLoaded(true);
            })
            .catch((error) => {
                console.error("Failed to load the user dictionary:", error);
                toast(typeof error === "string" ? error : "ユーザー辞書を読めませんでした");
            });
    }, []);

    // 一覧の並びは、読みの順
    const rows = useMemo(
        () =>
            entries
                .map((entry, index) => ({ entry, index }))
                .filter(
                    ({ entry }) =>
                        filter === "" ||
                        entry.reading.includes(filter) ||
                        entry.word.includes(filter) ||
                        entry.comment.includes(filter),
                )
                .sort((a, b) => a.entry.reading.localeCompare(b.entry.reading, "ja")),
        [entries, filter],
    );

    const persist = async (next: Word[]) => {
        try {
            const saved = await invoke<{ entries: Word[] }>("save_user_dictionary", {
                dictionary: { entries: next },
            });
            setEntries(saved.entries);
            return saved.entries;
        } catch (error) {
            toast(typeof error === "string" ? error : "ユーザー辞書を保存できませんでした");
            return null;
        }
    };

    const select = (index: number) => {
        setSelected(index);
        setForm(entries[index]);
    };

    const reset = () => {
        setSelected(null);
        setForm(EMPTY);
    };

    // 入力を確かめて、整えた語を返す（読みのカタカナはひらがなになる）
    const checked = async (): Promise<Word | null> => {
        try {
            return await invoke<Word>("check_user_word", { word: form });
        } catch (error) {
            toast(typeof error === "string" ? error : "この内容では登録できません");
            return null;
        }
    };

    const add = async () => {
        const word = await checked();
        if (!word) return;
        if (entries.some((entry) => same(entry, word))) {
            toast("すでに登録されています");
            return;
        }
        if (await persist([...entries, word])) {
            toast("登録しました");
            reset();
        }
    };

    const update = async () => {
        if (selected === null) return;
        const word = await checked();
        if (!word) return;
        if (entries.some((entry, index) => index !== selected && same(entry, word))) {
            toast("すでに登録されています");
            return;
        }
        const next = entries.map((entry, index) => (index === selected ? word : entry));
        if (await persist(next)) {
            toast("更新しました");
            reset();
        }
    };

    const remove = async () => {
        if (selected === null) return;
        if (await persist(entries.filter((_, index) => index !== selected))) {
            toast("削除しました");
            reset();
        }
    };

    const field = (label: string, children: React.ReactNode) => (
        <label className="space-y-1">
            <span className="text-xs text-muted-foreground">{label}</span>
            {children}
        </label>
    );

    return (
        <div className="space-y-6">
            <section className="space-y-2">
                <h1 className="text-sm font-bold text-foreground">単語の登録</h1>
                <div className="space-y-4 rounded-xl border bg-card p-4">
                    <div className="grid grid-cols-2 gap-4">
                        {field(
                            "読み（ひらがな）",
                            <Input
                                value={form.reading}
                                disabled={!loaded}
                                onChange={(e) => setForm({ ...form, reading: e.target.value })}
                            />,
                        )}
                        {field(
                            "語句",
                            <Input
                                value={form.word}
                                disabled={!loaded}
                                onChange={(e) => setForm({ ...form, word: e.target.value })}
                            />,
                        )}
                        {field(
                            "品詞",
                            <Select value={form.pos} onValueChange={(pos) => setForm({ ...form, pos })}>
                                <SelectTrigger disabled={!loaded}>
                                    <SelectValue />
                                </SelectTrigger>
                                <SelectContent>
                                    {POS.map((p) => (
                                        <SelectItem key={p.value} value={p.value}>
                                            {p.label}
                                        </SelectItem>
                                    ))}
                                </SelectContent>
                            </Select>,
                        )}
                        {field(
                            "ユーザー コメント",
                            <Input
                                value={form.comment}
                                disabled={!loaded}
                                onChange={(e) => setForm({ ...form, comment: e.target.value })}
                            />,
                        )}
                    </div>
                    <div className="flex items-center gap-2">
                        {selected === null ? (
                            <Button disabled={!loaded} onClick={add}>
                                登録
                            </Button>
                        ) : (
                            <>
                                <Button onClick={update}>更新</Button>
                                <Button variant="secondary" onClick={remove}>
                                    削除
                                </Button>
                                <Button variant="ghost" onClick={reset}>
                                    選択を解除
                                </Button>
                            </>
                        )}
                        <p className="text-xs text-muted-foreground">
                            短縮よみは、読みを入力すると語句に置き換わります
                        </p>
                    </div>
                </div>
            </section>
            <section className="space-y-2">
                <div className="flex items-center justify-between">
                    <h1 className="text-sm font-bold text-foreground">単語の一覧（総数: {entries.length} 個）</h1>
                    <Input
                        className="w-56"
                        placeholder="絞り込み"
                        value={filter}
                        onChange={(e) => setFilter(e.target.value)}
                    />
                </div>
                <div className="max-h-[420px] overflow-auto rounded-xl border bg-card">
                    <table className="w-full text-sm">
                        <thead className="sticky top-0 bg-card text-left text-xs text-muted-foreground">
                            <tr className="border-b">
                                <th className="px-4 py-2 font-medium">読み</th>
                                <th className="px-4 py-2 font-medium">語句</th>
                                <th className="px-4 py-2 font-medium">品詞</th>
                                <th className="px-4 py-2 font-medium">ユーザー コメント</th>
                            </tr>
                        </thead>
                        <tbody>
                            {rows.map(({ entry, index }) => (
                                <tr
                                    key={`${entry.reading}\u0000${entry.word}\u0000${entry.pos}`}
                                    tabIndex={0}
                                    aria-selected={selected === index}
                                    className={
                                        "cursor-pointer border-b last:border-b-0 " +
                                        (selected === index ? "bg-primary text-primary-foreground" : "hover:bg-accent")
                                    }
                                    onClick={() => select(index)}
                                    onKeyDown={(e) => {
                                        if (e.key === "Enter" || e.key === " ") {
                                            e.preventDefault();
                                            select(index);
                                        }
                                    }}
                                >
                                    <td className="px-4 py-2">{entry.reading}</td>
                                    <td className="px-4 py-2">{entry.word}</td>
                                    <td className="px-4 py-2">{posLabel(entry.pos)}</td>
                                    <td className="px-4 py-2">{entry.comment}</td>
                                </tr>
                            ))}
                            {rows.length === 0 && (
                                <tr>
                                    <td colSpan={4} className="px-4 py-6 text-center text-muted-foreground">
                                        {loaded ? "登録されている単語はありません" : "読み込み中…"}
                                    </td>
                                </tr>
                            )}
                        </tbody>
                    </table>
                </div>
            </section>
        </div>
    );
};
