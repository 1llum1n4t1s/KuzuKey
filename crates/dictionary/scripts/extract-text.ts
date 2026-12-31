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
