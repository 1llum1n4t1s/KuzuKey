// 片仮名の日本語名で英語名を引くゲームタイトルの表 `data/game-titles.tsv` を作る。
// 元は Wikidata（CC0）の、Steam のアプリ ID を持つ項目の日本語と英語のラベル。
//
//   bun --no-env-file crates/dictionary/scripts/game-titles.ts
//
// 取得日は `data/README.md`。
import { join } from "node:path";

const output = join(import.meta.dir, "../data/game-titles.tsv");
const query = `SELECT ?ja ?en WHERE {
  ?game wdt:P1733 ?id ; rdfs:label ?ja , ?en .
  FILTER(LANG(?ja) = "ja" && LANG(?en) = "en")
} ORDER BY ?ja ?en`;
const response = await fetch(`https://query.wikidata.org/sparql?query=${encodeURIComponent(query)}`, {
  headers: { Accept: "application/sparql-results+json", "User-Agent": "dictionary-build/1.0" },
});
if (!response.ok) throw new Error(`Wikidata: HTTP ${response.status}`);
const { results } = (await response.json()) as {
  results: { bindings: { ja: { value: string }; en: { value: string } }[] };
};
// 途中で切れた応答で表を作らない
if (results.bindings.length < 3000) throw new Error(`Wikidata: only ${results.bindings.length} rows`);

// 変換エンジンが 1 語として引ける読みの長さ（`dicdata_store.rs` の maxlength）
const LONGEST = 20;
const lines = new Set<string>();
let matched = 0;
let tooLong = 0;
for (const { ja, en } of results.bindings) {
  if (!/^[ァ-ヴー・ 　]+$/.test(ja.value)) continue;
  const title = en.value.replace(/[™®©]/g, "").replace(/\s+/g, " ").trim();
  if (!/^[\x20-\x7eÀ-ɏ’–—…]+$/.test(title) || !/[A-Za-z]/.test(title)) continue;
  const reading = ja.value
    .replace(/[・ 　]/g, "")
    .replace(/[ァ-ヶ]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0x60));
  matched++;
  if (reading.length < 3) continue;
  if (reading.length > LONGEST) {
    tooLong++;
    continue;
  }
  lines.add(`${reading}\t${title}`);
}

const header = [
  "# 片仮名の日本語名で引くゲームタイトル。`よみ<TAB>表記`。scripts/game-titles.ts が Wikidata（CC0）から作る",
  "# 手で直さない（言葉を足すときは english-extra.tsv）",
];
await Bun.write(output, [...header, ...[...lines].sort(), ""].join("\n"));
console.log(`rows=${results.bindings.length} katakana=${matched} tooLong=${tooLong} written=${lines.size}`);
