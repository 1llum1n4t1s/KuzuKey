import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [ipadicPath, mozcPath] = process.argv.slice(2);
if (!ipadicPath || !mozcPath) throw new Error("usage: part-of-speech.ts <left-id.def> <id.def>");

type Feature = string[];
const read = (path: string): string[] =>
  readFileSync(path, "utf8").trim().split("\n").map((line) => line.trim().replace(/^\S+ /, ""));
const ipadic = read(ipadicPath);
const mozc = read(mozcPath);
const ipadicFeatures = ipadic.map((feature) => feature.split(","));
const mozcFeatures = mozc.map((feature) => feature.split(","));

const hiragana = (text: string) =>
  text.replace(/[ァ-ヶ]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0x60));
const same = (a: Feature, b: Feature, fields: number) =>
  a.slice(0, fields).every((field, index) => field === b[index]);

const godan = (a: Feature, b: Feature) =>
  same(a, b, 4) && a[5] === b[5] && a[4] === "五段動詞" && b[4] === "五段・ラ行";

const closeness: ((a: Feature, b: Feature) => boolean)[] = [
  (a, b) => same(a, b, 6) && hiragana(a[6]) === hiragana(b[6]),
  (a, b) => same(a, b, 6) && b[6] === "*",
  (a, b) => same(a, b, 6),
  (a, b) => same(a, b, 5) && a[5].startsWith("口語基本形") && b[5] === "基本形",
  (a, b) => same(a, b, 5) && a[5].slice(0, 2) === b[5].slice(0, 2),
  (a, b) => same(a, b, 4) && a[4].split("・")[0] === b[4].split("・")[0] && a[5] === b[5],
  (a, b) =>
    godan(a, b) ||
    (same(a, b, 4) && a[5] === b[5] && a[4].startsWith("五段・") && b[4] === "五段動詞"),
  (a, b) => same(a, b, 2) && a[5] === b[5],
  (a, b) => a[0] === b[0] && a[5] === b[5],
  (a, b) => same(a, b, 2),
  (a, b) => a[0] === b[0],
];
const closest = (feature: Feature, others: Feature[]): number => {
  for (const close of closeness) {
    const index = others.findIndex((other) => close(feature, other));
    if (index >= 0) return index;
  }
  throw new Error(`no similar part of speech: ${feature}`);
};

const EOS = 1316;
const SYMBOL = 5;

const cids = mozc.map((feature, id) => {
  if (id === 0) return 0;
  const exact = ipadic.indexOf(feature);
  return exact >= 0 ? exact : ~closest(mozcFeatures[id], ipadicFeatures);
});
const exactIds = new Map(cids.map((cid, id) => [cid, id]));
const sources = Array.from({ length: 1319 }, (_, cid) => {
  if (cid === EOS) return 0;
  const like = cid > EOS ? SYMBOL : cid;
  return exactIds.get(like) ?? closest(ipadicFeatures[like], mozcFeatures);
});

const root = join(import.meta.dir, "../../..");
writeFileSync(join(root, "crates/dictionary/data/cid-to-mozc.txt"), sources.join("\n") + "\n");
const rust = join(
  root,
  "engine/rust/crates/kana-kanji-converter/src/dictionary_management/entry/mozc_cids.rs",
);
const head = readFileSync(rust, "utf8").split("pub(super) static")[0];
writeFileSync(
  rust,
  `${head}pub(super) static MOZC_CIDS: [i16; ${cids.length}] = [${cids.join(", ")}];\n`,
);
console.log(`Mozc だけの品詞: ${cids.filter((cid) => cid < 0).length}`);
