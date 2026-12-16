// 使い方: bun --no-env-file extract-text.ts <parquet の URL> <出力> [読む行グループの数]
//
// parquet の `text` の列を、1 行に 1 文の文章にする。affinity-build の入力になる。
import { asyncBufferFromUrl, parquetMetadataAsync, parquetRead } from "hyparquet@1.35.1";
import { compressors } from "hyparquet-compressors@1.1.5";

const [url, out, limit = "Infinity"] = process.argv.slice(2);
if (!url || !out) throw new Error("usage: extract-text.ts <parquet url> <out> [row groups]");

const file = await asyncBufferFromUrl({ url });
const metadata = await parquetMetadataAsync(file);
const writer = Bun.file(out).writer();
let rowStart = 0;
let sentences = 0;
for (const group of metadata.row_groups.slice(0, Number(limit))) {
  const rowEnd = rowStart + Number(group.num_rows);
  await parquetRead({
    file, metadata, compressors, columns: ["text"], rowStart, rowEnd,
    onComplete(rows) {
      for (const [text] of rows as unknown as string[][]) {
        for (const line of text.split("\n")) {
          // 「。」の無い行は、見出しや一覧
          if (!line.includes("。")) continue;
          for (const sentence of line.split(/[。！？]/)) {
            const length = [...sentence].length;
            if (length < 6 || length > 200) continue;
            writer.write(sentence + "\n");
            sentences += 1;
          }
        }
      }
    },
  });
  await writer.flush();
  rowStart = rowEnd;
}
await writer.end();
console.log(`${out}: ${rowStart} documents, ${sentences} sentences`);
