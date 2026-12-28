import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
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
import { describeError, enqueue } from "@/lib/config";

export type Word = { reading: string; word: string; pos: string; comment: string };
type Format = "microsoft-ime" | "google" | "atok";

type ImportPreview = {
    file_name: string;
    // 見出しの無いファイルは null（どの製品で書き出したかは分からない）
    format: Format | null;
    encoding: string;
    words: Word[];
    as_noun: number;
    already_registered: number;
    duplicates: number;
    over_limit: number;
    excluded: { reason: string; count: number }[];
    max: number;
};

type AddResult = { dictionary: { entries: Word[] }; added: number };
type ExportResult = { file_name: string; count: number; atok_risky: number };

const FORMATS: { value: Format; label: string }[] = [
    { value: "microsoft-ime", label: "Microsoft IME" },
    { value: "google", label: "Google 日本語入力" },
    { value: "atok", label: "ATOK" },
];

const formatLabel = (value: Format | null) =>
    FORMATS.find((format) => format.value === value)?.label ?? "タブ区切りテキスト";

/** 追加する前に確かめる内容。追加しない語は、理由ごとの数を出す。 */
function ImportSummary({ preview }: { preview: ImportPreview }) {
    const { words, as_noun, already_registered, duplicates, over_limit, excluded, max } = preview;
    return (
        <div className="space-y-2 [overflow-wrap:anywhere]">
            <p>
                {preview.file_name}（{formatLabel(preview.format)}、{preview.encoding}）
            </p>
            {as_noun > 0 && <p>名詞として追加する語: {as_noun} 語</p>}
            {(already_registered > 0 || duplicates > 0) && (
                <p>
                    登録済み {already_registered} 語・ファイル内の重複 {duplicates} 語は飛ばします
                </p>
            )}
            {over_limit > 0 && (
                <p>
                    上限 {max} 語のため、先頭から {words.length} 語だけ追加します（{over_limit} 語は追加しません）
                </p>
            )}
            {excluded.length > 0 && (
                <div>
                    <p>次の行は追加しません</p>
                    <ul className="list-disc pl-5 text-left">
                        {excluded.map(({ reason, count }) => (
                            <li key={reason}>
                                {reason}: {count} 行
                            </li>
                        ))}
                    </ul>
                </div>
            )}
        </div>
    );
}

/** ユーザー辞書の一覧の「インポート」と「エクスポート」。 */
export function DictionaryTransfer({ count, onImported }: { count: number; onImported: (entries: Word[]) => void }) {
    // 閉じる間の表示が消えないように、内容と開閉を分ける
    const [preview, setPreview] = useState<ImportPreview | null>(null);
    const [confirming, setConfirming] = useState(false);
    const [exporting, setExporting] = useState(false);
    const [reading, setReading] = useState(false);

    // ファイルの選択は保存の順番待ちに入れない（ダイアログを開いている間、他の保存を止めないため）
    const pick = async () => {
        if (reading) return;
        setReading(true);
        try {
            const picked = await invoke<ImportPreview | null>("read_user_dictionary_import");
            if (picked) {
                setPreview(picked);
                setConfirming(true);
            }
        } catch (error) {
            toast("インポートできませんでした", { description: describeError(error) });
        } finally {
            setReading(false);
        }
    };

    const add = (words: Word[]) =>
        enqueue(async () => {
            try {
                const result = await invoke<AddResult>("add_user_dictionary_words", { words });
                onImported(result.dictionary.entries);
                toast(`${result.added} 語を追加しました`);
            } catch (error) {
                toast("インポートできませんでした", { description: describeError(error) });
            }
        });

    // 直前の保存が終わってから読むように、順番待ちに入れる
    const exportAs = (format: Format) =>
        enqueue(async () => {
            try {
                const result = await invoke<ExportResult | null>("export_user_dictionary", { format });
                if (!result) return;
                toast(`${result.count} 語を書き出しました（${result.file_name}）`, {
                    description:
                        result.atok_risky > 0
                            ? `読みが 32 文字を超える語と、長音で始まる語が ${result.atok_risky} 語あります。ATOK では登録できない恐れがあります。`
                            : undefined,
                    classNames: { title: "[overflow-wrap:anywhere]" },
                });
            } catch (error) {
                toast("エクスポートできませんでした", { description: describeError(error) });
            }
        });

    const addable = preview?.words.length ?? 0;

    return (
        <div className="flex gap-2">
            <Button
                type="button"
                variant="outline"
                size="sm"
                className="aria-disabled:opacity-50"
                aria-disabled={reading}
                onClick={pick}
            >
                インポート
            </Button>
            <Button type="button" variant="outline" size="sm" disabled={count === 0} onClick={() => setExporting(true)}>
                エクスポート
            </Button>
            <AlertDialog open={confirming} onOpenChange={setConfirming}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>
                            {addable > 0 ? `${addable} 語を追加しますか？` : "追加できる単語はありません"}
                        </AlertDialogTitle>
                        <AlertDialogDescription asChild>
                            <div>{preview && <ImportSummary preview={preview} />}</div>
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <AlertDialogFooter>
                        <AlertDialogCancel>{addable > 0 ? "キャンセル" : "閉じる"}</AlertDialogCancel>
                        {addable > 0 && (
                            <AlertDialogAction onClick={() => preview && add(preview.words)}>追加する</AlertDialogAction>
                        )}
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
            <AlertDialog open={exporting} onOpenChange={setExporting}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>エクスポートする形式を選んでください</AlertDialogTitle>
                        <AlertDialogDescription>
                            {count} 語を、選んだ製品で取り込めるテキストファイルに書き出します。
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    <div className="grid gap-2">
                        {FORMATS.map(({ value, label }) => (
                            <AlertDialogAction key={value} onClick={() => exportAs(value)}>
                                {label}
                            </AlertDialogAction>
                        ))}
                    </div>
                    <AlertDialogFooter>
                        <AlertDialogCancel>キャンセル</AlertDialogCancel>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </div>
    );
}
