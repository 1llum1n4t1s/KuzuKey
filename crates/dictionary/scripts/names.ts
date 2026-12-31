import { join } from "node:path";

const [jmnedict, mozc] = process.argv.slice(2);
if (!jmnedict || !mozc) throw new Error("usage: names.ts <JMnedict.xml.gz> <Mozc の src/data>");
const output = join(import.meta.dir, "../data/names.tsv");

const SHORTEST = 2;
const MOST = 30;
const GIVEN = "1922";
const FAMILY = "1923";

const toKatakana = (text: string) =>
  text.replace(/[ぁ-ゖ]/g, (c) => String.fromCharCode(c.charCodeAt(0) + 0x60));

const known = new Set<string>();
const cost = new Map<string, number>();
const kanji = new Map<string, number>();
for (let index = 0; index < 10; index++) {
  const file = join(mozc, `dictionary_oss/dictionary0${index}.txt`);
  for (const line of (await Bun.file(file).text()).split("\n")) {
    const [ruby, left, , value, word] = line.trimEnd().split("\t");
    if (!ruby || !word) continue;
    known.add(`${toKatakana(ruby)}\t${word}`);
    if (left !== GIVEN && left !== FAMILY) continue;
    if ([...word].length > 1) cost.set(word, Math.min(Number(value), cost.get(word) ?? Infinity));
    if (left === GIVEN) {
      for (const c of word) kanji.set(c, (kanji.get(c) ?? 0) + 1);
    }
  }
}

type Kind = "名" | "姓";
const names = new Map<string, { reading: string; kind: Kind; words: Set<string> }>();
const xml = new TextDecoder().decode(Bun.gunzipSync(await Bun.file(jmnedict).bytes()));
let spellings: string[] = [];
let readings: { text: string; only: string[] }[] = [];
let types = new Set<string>();
let entries = 0;
const inside = (line: string) => line.slice(line.indexOf(">") + 1, line.lastIndexOf("</"));
for (const line of xml.split("\n")) {
  if (line.startsWith("<keb>")) spellings.push(inside(line));
  else if (line.startsWith("<reb>")) readings.push({ text: inside(line), only: [] });
  else if (line.startsWith("<re_restr>")) readings.at(-1)?.only.push(inside(line));
  else if (line.startsWith("<name_type>")) types.add(inside(line).replace(/[&;]/g, ""));
  else if (line.startsWith("</entry>")) {
    entries++;
    const kinds: Kind[] = [];
    if (types.has("given") || types.has("fem") || types.has("masc")) kinds.push("名");
    if (types.has("surname")) kinds.push("姓");
    for (const { text: reading, only } of readings) {
      if (!/^[ぁ-ゖー]+$/.test(reading) || reading.length < SHORTEST) continue;
      for (const word of only.length > 0 ? only : spellings) {
        if (!/^[\p{Script=Han}々〆ヶぁ-ゖァ-ヺー]+$/u.test(word) || !/\p{Script=Han}/u.test(word)) continue;
        if (known.has(`${toKatakana(reading)}\t${word}`)) continue;
        for (const kind of kinds) {
          const key = `${reading}\t${kind}`;
          const found = names.get(key) ?? { reading, kind, words: new Set<string>() };
          found.words.add(word);
          names.set(key, found);
        }
      }
    }
    spellings = [];
    readings = [];
    types = new Set();
  }
}
if (entries < 700_000) throw new Error(`JMnedict: only ${entries} entries`);

const usual = (word: string) => {
  const letters = [...word];
  return letters.reduce((sum, c) => sum + Math.log1p(kanji.get(c) ?? 0), 0) / letters.length;
};
const byUse = (a: string, b: string) =>
  (cost.get(a) ?? Infinity) - (cost.get(b) ?? Infinity) || usual(b) - usual(a) || (a < b ? -1 : 1);

const lines: string[] = [];
const sorted = [...names.entries()].sort(([a], [b]) => (a < b ? -1 : 1));
for (const [, { reading, kind, words }] of sorted) {
  for (const word of [...words].sort(byUse).slice(0, MOST)) {
    lines.push(`${reading}\t${word}\t${kind}`);
  }
}

const header = [
  "# Mozc の辞書に無い苗字と下の名前。`よみ<TAB>表記<TAB>名か姓`。scripts/names.ts が JMnedict（CC BY-SA 4.0）から作る",
  "# 手で直さない（名前を足すときは names-extra.tsv）。同じ読みの中は、よく使われそうな順",
];
await Bun.write(output, [...header, ...lines, ""].join("\n"));
console.log(`entries=${entries} readings=${names.size} written=${lines.length}`);
