import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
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
import type { Word } from "@/components/dictionary-transfer";
import { describeError, enqueue } from "@/lib/config";

type Found = { word: string; reading: string; count: number; uncertain: boolean };
type Unread = { name: string; pages: number[] };
type Preview = { words: Found[]; max: number; unread: Unread[] };
type Row = Found & { chosen: boolean };
type AddResult = { dictionary: { entries: Word[] }; added: number; over_limit: number };

// 登録できる読み（crates/shared の user_dictionary と同じ）
const READING = /^[ぁ-ゖァ-ヶ・ー]{1,60}$/;
const valid = (row: Row) => READING.test(row.reading.trim());

// 読めなかったページの多い文書でも、表示が長くなりすぎないようにする
const PAGES_SHOWN = 10;
const unreadPages = ({ name, pages }: Unread) => {
    const rest = pages.length - PAGES_SHOWN;
    return `${name} の ${pages.slice(0, PAGES_SHOWN).join("・")} ページ${rest > 0 ? `（ほか ${rest} ページ）` : ""}`;
};

// 調べている途中の結果。ほかの画面へ移って戻っても、二重に始めず続きを待つ
let searching: Promise<Preview | null> | null = null;

/** ユーザー辞書の一覧の「文書から追加」。文書から言葉を拾い、選んだものだけを足す。 */
export function DocumentWords({ onAdded }: { onAdded: (entries: Word[]) => void }) {
    const [rows, setRows] = useState<Row[]>([]);
    const [max, setMax] = useState(0);
    const [unread, setUnread] = useState<Unread[]>([]);
    const [choosing, setChoosing] = useState(false);
    const [reading, setReading] = useState(false);
    // 読みか選択を直したか
    const [edited, setEdited] = useState(false);

    const mounted = useRef(false);
    const button = useRef<HTMLButtonElement>(null);

    const pick = async () => {
        searching ??= invoke<Preview | null>("find_words_in_documents");
        const search = searching;
        setReading(true);
        try {
            const found = await search.finally(() => {
                if (mounted.current) searching = null;
            });
            if (found && mounted.current) {
                // 読みが不確かな言葉は、確かめてから選んでもらう
                setRows(found.words.map((word) => ({ ...word, chosen: !word.uncertain })));
                setMax(found.max);
                setUnread(found.unread);
                setEdited(false);
                setChoosing(true);
            }
        } catch (error) {
            if (!mounted.current) return;
            toast("文書を調べられませんでした", {
                description: describeError(error),
                classNames: { description: "[overflow-wrap:anywhere]" },
            });
        } finally {
            setReading(false);
        }
    };

    useEffect(() => {
        mounted.current = true;
        if (searching) void pick();
        return () => {
            mounted.current = false;
        };
        // 画面を開いたときだけ
    }, []);

    const chosen = rows.filter((row) => row.chosen);
    const invalid = chosen.filter((row) => !valid(row)).length;

    const add = () =>
        enqueue(async () => {
            const words: Word[] = chosen.map(({ word, reading }) => ({ word, reading, pos: "noun", comment: "" }));
            try {
                const result = await invoke<AddResult>("add_user_dictionary_words", { words });
                onAdded(result.dictionary.entries);
                toast(`${result.added} 語を追加しました`, {
                    description:
                        result.over_limit > 0
                            ? `辞書がいっぱいのため、${result.over_limit} 語は追加していません`
                            : undefined,
                });
            } catch (error) {
                // 直した読みと選んだ語を失わないように、一覧に戻す
                setChoosing(true);
                toast("追加できませんでした", { description: describeError(error) });
            }
        });

    const edit = (apply: (row: Row, index: number) => Row) => {
        setEdited(true);
        setRows((current) => current.map(apply));
    };
    const change = (index: number, next: Partial<Row>) =>
        edit((row, i) => (i === index ? { ...row, ...next } : row));

    return (
        <>
            <Button
                ref={button}
                type="button"
                variant="outline"
                size="sm"
                className="aria-disabled:opacity-50"
                aria-disabled={reading}
                onClick={() => {
                    if (reading) return;
                    void pick();
                }}
            >
                {reading ? "調べています…" : "文書から追加"}
            </Button>
            <AlertDialog open={choosing} onOpenChange={setChoosing}>
                <AlertDialogContent
                    className="sm:max-w-2xl"
                    // ページを移って戻った後の結果は、ボタンを押さずに開くので、閉じた後の行き先をここで決める
                    onCloseAutoFocus={(event) => {
                        event.preventDefault();
                        button.current?.focus();
                    }}
                    // 変換を取り消す Esc、読みや選択を直した後の Esc では閉じない
                    onEscapeKeyDown={(event) => {
                        if (edited || event.isComposing || event.keyCode === 229) event.preventDefault();
                    }}
                >
                    <AlertDialogHeader>
                        <AlertDialogTitle>
                            {rows.length > 0 ? "追加する単語を選んでください" : "追加できる単語はありません"}
                        </AlertDialogTitle>
                        <AlertDialogDescription>
                            {rows.length > 0
                                ? `今の変換では出にくい言葉を、文書に多く出てくる順に並べています${
                                      rows.length >= max ? `（${max} 語まで）` : ""
                                  }。「要確認」は読みを推定した言葉です。読みはここで直せます。`
                                : "文書の言葉は、どれも登録しなくても変換できるか、読みが分かりませんでした。"}
                            {unread.length > 0 && (
                                <span className="mt-2 block max-h-24 overflow-auto text-foreground [overflow-wrap:anywhere]">
                                    読めなかったページがあり、その言葉は入っていません:{" "}
                                    {unread.map(unreadPages).join("、")}
                                </span>
                            )}
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    {rows.length > 0 && (
                        <div className="max-h-[50vh] overflow-auto rounded-md border">
                            <table className="w-full table-fixed text-sm [overflow-wrap:anywhere]">
                                <thead className="sticky top-0 z-10 bg-popover text-left text-xs text-muted-foreground">
                                    <tr className="border-b">
                                        <th className="w-10 px-3 py-2">
                                            <input
                                                type="checkbox"
                                                className="block size-4 accent-primary"
                                                aria-label="すべて選ぶ"
                                                checked={chosen.length === rows.length}
                                                ref={(box) => {
                                                    if (box)
                                                        box.indeterminate = chosen.length > 0 && chosen.length < rows.length;
                                                }}
                                                onChange={(event) => {
                                                    const { checked } = event.target;
                                                    edit((row) => ({ ...row, chosen: checked }));
                                                }}
                                            />
                                        </th>
                                        <th className="px-3 py-2 font-medium">語句</th>
                                        <th className="px-3 py-2 font-medium">読み</th>
                                        <th className="w-16 px-3 py-2 font-medium">回数</th>
                                        <th className="w-20 px-3 py-2 font-medium">
                                            <span className="sr-only">状態</span>
                                        </th>
                                    </tr>
                                </thead>
                                <tbody>
                                    {rows.map((row, index) => (
                                        <tr key={row.word} className="border-b last:border-b-0">
                                            <td className="px-3 py-1.5">
                                                <input
                                                    type="checkbox"
                                                    className="block size-4 accent-primary"
                                                    aria-label={`${row.word}を追加する`}
                                                    checked={row.chosen}
                                                    onChange={(event) => change(index, { chosen: event.target.checked })}
                                                />
                                            </td>
                                            <td className="px-3 py-1.5">{row.word}</td>
                                            <td className="px-3 py-1.5">
                                                <Input
                                                    className="h-8"
                                                    aria-label={`${row.word}の読み`}
                                                    aria-invalid={row.chosen && !valid(row)}
                                                    value={row.reading}
                                                    onChange={(event) =>
                                                        change(index, { reading: event.target.value, chosen: true })
                                                    }
                                                />
                                            </td>
                                            <td className="px-3 py-1.5 tabular-nums">{row.count}</td>
                                            <td className="px-3 py-1.5 text-xs text-muted-foreground">
                                                {row.uncertain && "要確認"}
                                            </td>
                                        </tr>
                                    ))}
                                </tbody>
                            </table>
                        </div>
                    )}
                    {invalid > 0 && (
                        <p role="alert" className="text-xs text-destructive">
                            読みに使えるのは、ひらがな、長音（ー）、中黒（・）だけで、60 文字までです（{invalid} 語）
                        </p>
                    )}
                    <AlertDialogFooter>
                        <AlertDialogCancel>{rows.length > 0 ? "キャンセル" : "閉じる"}</AlertDialogCancel>
                        {rows.length > 0 && (
                            <AlertDialogAction disabled={chosen.length === 0 || invalid > 0} onClick={add}>
                                {chosen.length} 語を追加する
                            </AlertDialogAction>
                        )}
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </>
    );
}
