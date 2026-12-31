import { createRequire } from "node:module";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { dirname, join } from "node:path";

const [dir, out, countArg] = process.argv.slice(2);
if (!dir || !out) throw new Error("usage: spoken-chat.ts <dialogues dir> <out tsv> [count]");
const count = Number(countArg ?? 300);

const require = createRequire(import.meta.url);
const kuromoji = require("kuromoji");
const dicPath = join(dirname(require.resolve("kuromoji/package.json")), "dict");
const tokenizer: any = await new Promise((resolve, reject) =>
  kuromoji.builder({ dicPath }).build((e: unknown, t: unknown) => (e ? reject(e) : resolve(t))),
);

const POLITE = new Set(["です", "ます", "ござる", "くださる", "いただく", "頂く", "下さる", "ませ", "でしょ"]);
const POLITE_TEXT = /です|ます|ました|でした|ください|下さい|ございま|ませ|でしょ|頂|いただ/;
const PUNCT = /[、。！？!?…，．,.]/g;
const PUNCT_ONLY = /^[、。！？!?…，．,.]+$/;
const ALLOWED = /^[\u3041-\u3096\u30a1-\u30fa\u30fc\u4e00-\u9fff々]+$/;
const KANJI = /[\u4e00-\u9fff々]/;

function toHiragana(text: string): string {
  return text.replace(/[\u30a1-\u30f6]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0x60));
}

function convert(text: string): { reading: string; expected: string } | null {
  const expected = text.replace(PUNCT, "").trim();
  if (!ALLOWED.test(expected)) return null;
  if (!KANJI.test(expected)) return null;
  if (POLITE_TEXT.test(expected)) return null;
  let reading = "";
  for (const token of tokenizer.tokenize(text)) {
    if (PUNCT_ONLY.test(token.surface_form)) continue;
    if (token.pos === "名詞" && token.pos_detail_1 === "固有名詞") return null;
    if (token.pos === "名詞" && token.pos_detail_1 === "数") return null;
    if (POLITE.has(token.basic_form) || POLITE.has(token.surface_form)) return null;
    const reading_k: string | undefined = token.reading;
    if (!reading_k || reading_k === "*") return null;
    reading += toHiragana(reading_k);
  }
  if (reading.length < 8 || reading.length > 30) return null;
  return { reading, expected };
}

const rank = (key: string) => createHash("sha256").update(`spoken-chat:${key}`).digest("hex");

const picked: { rank: string; reading: string; expected: string }[] = [];
const seen = new Set<string>();
for (const name of readdirSync(dir).filter((n) => n.endsWith(".json")).sort()) {
  const dialogue = JSON.parse(readFileSync(join(dir, name), "utf8"));
  const candidates: typeof picked = [];
  for (const u of dialogue.utterances) {
    if (u.utterance_id < 2) continue;
    const text: string = u.text;
    const c = convert(text);
    if (!c || seen.has(c.expected)) continue;
    candidates.push({ rank: rank(`${name}:${u.utterance_id}`), ...c });
  }
  candidates.sort((a, b) => a.rank.localeCompare(b.rank));
  if (candidates[0]) {
    seen.add(candidates[0].expected);
    picked.push(candidates[0]);
  }
}
picked.sort((a, b) => a.rank.localeCompare(b.rank));
const rows = picked.slice(0, count).map((p) => `${p.reading}\t${p.expected}`);
writeFileSync(out, rows.join("\n") + "\n");
console.log(`candidates=${picked.length} written=${rows.length}`);
