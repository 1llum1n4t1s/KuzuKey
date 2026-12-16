// 読みで引く英単語の表 `data/english.tsv` を作る。元は 2 つ。
//
// 1. JMdict の外来語。訳語のうち、読みと発音が似ているもの（外来語の元の英語）だけを残す
// 2. よく使う英単語を e2k（`english-readings`）で片仮名にしたもの。1 に無い語（detonator など）を補う
//
//   bun --no-env-file crates/dictionary/scripts/english.ts <JMdict_e.gz> <en_full.txt> <SCOWL の final> <Mozc の src/data>
//
// 取得元と版は `data/README.md`。
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

const [source, frequencies, scowl, mozc] = Bun.argv.slice(2);
if (!source || !frequencies || !scowl || !mozc) {
  throw new Error("usage: english.ts <JMdict_e.gz> <en_full.txt> <scowl final> <mozc data>");
}
const root = join(import.meta.dir, "../../..");
const output = join(import.meta.dir, "../data/english.tsv");

/** 片仮名の子音。母音と長音・促音は比べない */
const KANA: Record<string, string> = {};
for (const [sound, letters] of Object.entries({
  k: "カキクケコ", g: "ガギグゲゴ", s: "サシスセソ", z: "ザズゼゾ", j: "ジヂ", t: "タテト", c: "チ", u: "ツヅ",
  d: "ダデド", n: "ナニヌネノン", h: "ハヒヘホ", f: "フ", b: "バビブベボヴ", p: "パピプペポ", m: "マミムメモ",
  y: "ヤユヨ", r: "ラリルレロ", w: "ワ",
})) for (const letter of letters) KANA[letter] = sound;

/** 小書きの仮名と組になる音 */
const PAIRS: [RegExp, string][] = [
  [/シ[ャュェョ]?/g, "S"], [/チ[ャュェョ]?/g, "C"], [/ジ[ャュェョ]?|ヂ/g, "j"],
  [/テ[ィュ]|トゥ/g, "t"], [/デ[ィュ]|ドゥ/g, "d"], [/ツ(?=[ァィェォ])/g, "u"],
  [/フ(?=[ァィェォュ])/g, "f"], [/ウ(?=[ィェォ])/g, "w"], [/ク(?=[ァィェォ])/g, "kw"],
];

function kanaSound(reading: string): string {
  let text = reading;
  for (const [pattern, sound] of PAIRS) text = text.replace(pattern, sound);
  const sounds = [...text].map((c) => KANA[c] ?? (/[A-Za-z]/.test(c) ? c : "")).join("");
  // 母音で始まる語は、頭の母音を 1 つの音として残す
  return (/^[アイウエオァィゥェォ]/.test(reading) && !/^ウ[ィェォ]/.test(reading) ? "A" : "") + sounds;
}

function englishSound(word: string): string {
  let text = word.toLowerCase().normalize("NFD").replace(/[^a-z ]/g, "");
  const initial = /^[aeiou]/.test(text) ? "A" : "";
  text = text
    .split(" ")
    .map((part) =>
      part
        .replace(/^kn/, "n")
        .replace(/^wr/, "r")
        .replace(/^ps/, "s")
        .replace(/mb$/, "m")
        .replace(/[ts]ion/g, "Sn")
        .replace(/ture/g, "Cr")
        .replace(/tch|ch/g, "C")
        .replace(/sh/g, "S")
        .replace(/ph/g, "f")
        .replace(/th/g, "s")
        .replace(/gh(?![aeiou])/g, "")
        .replace(/dg/g, "j")
        .replace(/ck/g, "k")
        .replace(/qu/g, "kw")
        .replace(/wh/g, "w")
        .replace(/c(?=[eiy])/g, "s")
        .replace(/c/g, "k")
        .replace(/q/g, "k")
        .replace(/x/g, "ks")
        // 母音の後ろで子音の前か語末の r・w・h は、長音になって消える
        .replace(/(?<=[aeiouy])[rwh](?![aeiouy])/g, "")
        .replace(/y(?![aeiou])|(?<![^aeiou])y/g, "")
        .replace(/[aeiou]/g, ""),
    )
    .join("");
  return initial + text;
}

/** 仮名と英語の書き分けが一定しない音は、同じ音にする */
function fold(sound: string): string {
  return sound
    .replace(/l/g, "r")
    .replace(/v/g, "b")
    .replace(/[fh]/g, "h")
    .replace(/[zs]/g, "s")
    .replace(/[jg]/g, "g")
    .replace(/u/g, "s")
    .replace(/(.)\1+/g, "$1");
}

function distance(a: string, b: string): number {
  let row = Array.from({ length: b.length + 1 }, (_, i) => i);
  for (let i = 1; i <= a.length; i++) {
    const next = [i];
    for (let j = 1; j <= b.length; j++) {
      next[j] = Math.min(row[j]! + 1, next[j - 1]! + 1, row[j - 1]! + (a[i - 1] === b[j - 1] ? 0 : 1));
    }
    row = next;
  }
  return row[b.length]!;
}

function soundsAlike(reading: string, word: string): boolean {
  const a = fold(kanaSound(reading));
  const b = fold(englishSound(word));
  if (!a || !b || a[0] !== b[0]) return false;
  // 子音が少ない語は 1 つ違うだけで別の語なので、一致を求める
  const allowed = Math.floor(Math.max(a.length, b.length) / 4);
  return distance(a, b) <= allowed;
}

const xml = new TextDecoder().decode(Bun.gunzipSync(await Bun.file(source).bytes()));
const found = new Map<string, Set<string>>();
for (const [entry] of xml.matchAll(/<entry>[\s\S]*?<\/entry>/g)) {
  const readings = [...entry.matchAll(/<reb>([^<]+)<\/reb>/g)]
    .map((m) => m[1]!)
    .filter((reading) => /^[ァ-ヴー・]+$/.test(reading));
  if (!readings.length) continue;
  for (const [sense] of entry.matchAll(/<sense>[\s\S]*?<\/sense>/g)) {
    // 英語以外から来た語と和製英語は、訳語が元の語ではない
    if (/<lsource[^>]*(xml:lang="(?!eng)|ls_wasei)/.test(sense)) continue;
    for (const [, gloss] of sense.matchAll(/<gloss(?: g_type="(?:lit|tm)")?>([^<]+)<\/gloss>/g)) {
      const word = gloss!
        .replace(/&apos;/g, "'")
        .replace(/&amp;/g, "&")
        .replace(/\([^()]*\)/g, "")
        .replace(/^(to|a|an|the) /, "")
        .replace(/\s+/g, " ")
        .trim();
      if (word.length < 2 || word.length > 30 || word.split(" ").length > 3) continue;
      if (!/^[A-Za-zÀ-ɏ][A-Za-zÀ-ɏ0-9 '&.+-]*$/.test(word)) continue;
      for (const reading of readings) {
        const katakana = reading.replace(/・/g, "");
        if (katakana.length < 2 || !soundsAlike(katakana, word)) continue;
        const hiragana = katakana.replace(/[ァ-ヶ]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0x60));
        let words = found.get(hiragana);
        if (!words) found.set(hiragana, (words = new Set()));
        if (words.size < 3) words.add(word);
      }
    }
  }
}


const toHiragana = (reading: string) =>
  reading.replace(/[ァ-ヶ]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0x60));

// 漢字かひらがなで書く語の読みには、作った読みを足さない（「その」に sono が出ないように）
const native = new Set<string>();
for (let index = 0; index < 10; index++) {
  const file = join(mozc, `dictionary_oss/dictionary${String(index).padStart(2, "0")}.txt`);
  for (const line of (await Bun.file(file).text()).split("\n")) {
    const [ruby, , , , word] = line.trimEnd().split("\t");
    if (ruby && word && (/\p{Script=Han}/u.test(word) || (word === ruby && /^[ぁ-ゖー]+$/.test(word)))) {
      native.add(ruby);
    }
  }
}

// 英語辞書の語（固有名詞の一覧は読まない）
const dictionary = new Set<string>();
for (const name of readdirSync(scowl)) {
  const size = name.match(/^(?:english|american|british)-words\.(\d+)$/)?.[1];
  if (!size || Number(size) > 80) continue;
  for (const word of readFileSync(join(scowl, name), "latin1").split(/\r?\n/)) dictionary.add(word);
}
if (!dictionary.size) throw new Error(`no SCOWL word lists in ${scowl}`);

// 使われる回数の多い順。上位の語はそのまま、その後ろは字幕の誤字や人名が多いので、英語辞書の語だけ使う
const UNFILTERED = 50_000;
const words = (await Bun.file(frequencies).text())
  .split("\n")
  .map((line) => line.split(" ")[0]!)
  .filter((word, rank) => /^[a-z]{4,}$/.test(word) && (rank < UNFILTERED || dictionary.has(word)));
const model = Bun.spawn(
  ["cargo", "run", "--quiet", "--release", "--locked", "--target-dir", join(root, "target/english-readings"),
    "--manifest-path", join(import.meta.dir, "english-readings/Cargo.toml")],
  { stdin: new Blob([words.join("\n") + "\n"]), stderr: "inherit" },
);
const generated = await new Response(model.stdout).text();
if ((await model.exited) !== 0) throw new Error("english-readings failed");

// e2k の読みが JMdict の読みと一致する割合（両方にある単語で数える）
const known = new Map<string, Set<string>>();
for (const [reading, words] of found) {
  for (const word of words) {
    let readings = known.get(word);
    if (!readings) known.set(word, (readings = new Set()));
    readings.add(reading);
  }
}

const fromJmdict = new Set(found.keys());
let compared = 0;
let matched = 0;
let added = 0;
for (const line of generated.split("\n")) {
  const [word, katakana] = line.trim().split("\t");
  if (!word || !katakana) continue;
  const reading = toHiragana(katakana).replace(/くぉ/g, "くお");
  const expected = known.get(word);
  if (expected) {
    compared++;
    if (expected.has(reading)) matched++;
  }
  // 末尾の長音を省く書き方（インベントリ）も引けるようにする
  const readings = reading.length >= 5 && reading.endsWith("ー") ? [reading, reading.slice(0, -1)] : [reading];
  for (const reading of readings) {
    if (reading.length < 3 || native.has(reading) || fromJmdict.has(reading) || found.has(reading)) continue;
    found.set(reading, new Set([word]));
    added++;
  }
}

const lines = [...found]
  .sort(([a], [b]) => (a < b ? -1 : 1))
  .flatMap(([reading, words]) => [...words].map((word) => `${reading}\t${word}`));
const header = [
  "# 片仮名の読みで引く英単語。`よみ<TAB>表記`。scripts/english.ts が JMdict・FrequencyWords・SCOWL・e2k から作る（CC BY-SA 4.0。SCOWL の表示は scowl-LICENSE.txt）",
  "# 手で直さない（言葉を足すときは english-extra.tsv）",
];
await Bun.write(output, [...header, ...lines, ""].join("\n"));
console.log(`readings=${found.size} words=${lines.length} generated=${added} e2kMatch=${matched}/${compared}`);
