# Zenzai のモデルと llama.cpp

- モデルは exe の隣の `zenz.gguf`。`cargo make fetch_zenz` が固定リビジョン・SHA-256 つきで取得する。
- 上流の llama.cpp が読めない GGUF は、`engine/rust` が読み込み時にメタデータを読み替える（ファイルは書き換えない。`engine/rust/DECISIONS.md` の ADR-030）。
- 同梱モデルは zenz-v3.2-small（GPT-2 の構造。ADR-049）。以前の zenz-v3.5-xsmall の構造（`zenz-hc4`）は `third_party/llama-cpp-sys-2`（crate の写しに移植したもの。`[patch.crates-io]`）で読む。`llama-cpp-2` を上げるときは写しへの移植も要るので、先に [third_party/llama-cpp-sys-2/KUZUKEY.md](../../third_party/llama-cpp-sys-2/KUZUKEY.md) を読む（ADR-031）。
- 同じ llama.cpp を言い換えのモデル（Hy-MT3。`crates/rewrite`）も使うので、`llama-cpp-2` か llama.cpp を上げるときは、言い換えも読めて動くことと、固定部の使い回しの結果が使い回さないときと一致することを確かめる（[docs/design/rewrite.md](../design/rewrite.md)）。
