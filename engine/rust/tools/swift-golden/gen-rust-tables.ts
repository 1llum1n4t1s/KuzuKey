// `GoldenGen unicode` の出力（全 Unicode スカラーの実測表）から、swift-utils が同梱する Rust のソースを作る。
// 使い方: bun --no-env-file gen-rust-tables.ts <unicode.json> <出力する .rs>
import { readFileSync, writeFileSync } from "node:fs";

const [input, output] = process.argv.slice(2);
if (!input || !output) throw new Error("usage: gen-rust-tables.ts <unicode.json> <out.rs>");
const t = JSON.parse(readFileSync(input, "utf8"));

function ranges(spec: string): [number, number][] {
  if (spec === "") return [];
  return spec.split(",").map((part) => {
    const [a, b] = part.split("-");
    return [Number.parseInt(a, 16), Number.parseInt(b ?? a, 16)] as [number, number];
  });
}

function rangeTable(name: string, doc: string, spec: string): string {
  const rs = ranges(spec);
  const body = rs.map(([a, b]) => `(0x${a.toString(16).toUpperCase()}, 0x${b.toString(16).toUpperCase()})`).join(", ");
  return `/// ${doc}\npub(crate) static ${name}: [(u32, u32); ${rs.length}] = [${body}];\n\n`;
}

function strLit(hexes: string): string {
  return `"${hexes
    .split(" ")
    .map((h) => `\\u{${h.toUpperCase()}}`)
    .join("")}"`;
}

function mapTable(name: string, doc: string, entries: string[][]): string {
  const body = entries.map(([cp, to]) => `(0x${cp.toUpperCase()}, ${strLit(to)})`).join(", ");
  return `/// ${doc}\npub(crate) static ${name}: [(u32, &str); ${entries.length}] = [${body}];\n\n`;
}

if (t.stdlibNfdMismatch.length !== 0) console.error(`note: stdlib == differs from Foundation NFD for ${t.stdlibNfdMismatch.length} scalars`);
if (t.singleNotOne !== "") console.error("note: some scalar is not a single Character");

let out = "//! Swift 6.4.3 で全 Unicode スカラーを実測した表（`tools/swift-golden` の `GoldenGen unicode` から\n//! `gen-rust-tables.ts` で生成）。手で編集しない。Rust の Unicode データの版が Swift と違っても、これで Swift に合わせる。\n\n";
out += rangeTable("LOWERCASE", "`Character.isLowercase` が真の 1 スカラー", t.lowercase);
out += rangeTable("UPPERCASE", "`Character.isUppercase` が真の 1 スカラー", t.uppercase);
out += rangeTable("ICU_LETTER", "ICU の正規表現 `\\p{L}`", t.icuLetter);
out += rangeTable("ICU_NUMBER", "ICU の正規表現 `\\p{N}`", t.icuNumber);
out += rangeTable("ICU_SEPARATOR", "ICU の正規表現 `\\p{Z}`", t.icuSeparator);
out += rangeTable("ICU_SPACE", "ICU の正規表現 `\\s`", t.icuSpace);
out += rangeTable("REPLACE_STOP", "直後に有ると Foundation の `replacingOccurrences` の一致を止めるスカラー", t.replaceStop);
out += mapTable("LOWERCASE_MAP", "`String(scalar).lowercased()`（変わるスカラーだけ。昇順）", t.lowercaseMap);
out += mapTable("UPPERCASE_MAP", "`String(scalar).uppercased()`（変わるスカラーだけ。昇順）", t.uppercaseMap);
writeFileSync(output, out);
console.log(`wrote ${output}`);
