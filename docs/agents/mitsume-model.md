# ニューラル変換のモデル（Mitsume）と ggml

- モデルは同梱しない。有効にすると、server（`crates/server/src/neural_model.rs`）が Hugging Face の固定したリビジョンから `%LOCALAPPDATA%\KuzuKey\models\mitsume-v1` に取得し、SHA-256 を照合する。`nano`・`medium` と、両方で使う辞書・語彙（`lexicon.dict`・`english.dat`・`vocab.json`）が入る。取得の仕組みは [rewrite-model-download.md](../design/rewrite-model-download.md)。
- モデルを替えるときは、`neural_model.rs` の `FILES` とフォルダー名 `FOLDER`（同じ名前のままだと、使っている途中のモデルを差し替えられない）、テストと測定用に同じファイルを `target/model` に置く `scripts/Build-Model.ps1`（`cargo make fetch_model`）、画面と文書の大きさの記載を合わせる。前のフォルダーは消えないので、消す処理も要る。
- 設定（`zenzai`）・feature（`zenzai-cpu`）・関数の名前は、前のモデル（zenz）のときのまま。画面では「ニューラル変換」と呼ぶ。
- 推論は `third_party/mitsume-engine`（写し。[KUZUKEY.md](../../third_party/mitsume-engine/KUZUKEY.md)）。ggml は `third_party/llama-cpp-sys-2` のものを共用するので、`llama-cpp-2` を上げるときは、ニューラル変換と言い換え（[docs/design/rewrite.md](../design/rewrite.md)）の両方が動き、結果が変わらないことを確かめる。写しの crate の上げ方は [third_party/llama-cpp-sys-2/KUZUKEY.md](../../third_party/llama-cpp-sys-2/KUZUKEY.md)。
- 二段の使い分けと読み込みは `crates/server/src/sentence_model.rs`、モデルの文を語の列に直す処理は `engine/rust` の `zenzai/sentence_model.rs`（ADR-068・069）。理由は [docs/design/neural-conversion.md](../design/neural-conversion.md)。
- モデル・写し・`ESCALATION_MARGIN`・`KEYSTROKE_ESCALATION_MARGIN`・`GUIDED_READING`・`GUIDED_ESCALATION_MARGIN`・`OVERTURNING_MARGIN`・学習語の加点を変えたら、次を確かめる。
  - 品質と速さ: [quality-measurement.md](quality-measurement.md)（打鍵ごと・再変換・学習）。
  - 実モデルのテスト: `KUZUKEY_MODEL=<target/model の絶対パス>` を付けて `cargo test -p kuzukey-server --features zenzai-cpu --test zenzai --test typo --test chosen --test clause_start --test dictionary_words -- --include-ignored`。`--test` を省くと、測定用のテストまで走る。
