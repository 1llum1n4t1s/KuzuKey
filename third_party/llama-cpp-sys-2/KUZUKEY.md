# KuzuKey 用の llama-cpp-sys-2

crates.io の `llama-cpp-sys-2` 0.1.161 の写しに、`zenz-hc4`（zenz-v3.5）を読むための移植を足したもの（ADR-031）。
ライセンスは crate が `LICENSE-MIT` / `LICENSE-APACHE`（utilityai/llama-cpp-rs の `e7af607` のもの）、llama.cpp が `llama.cpp/LICENSE`（MIT）。移植元は [azooKey/llama.cpp の PR 1](https://github.com/azooKey/llama.cpp/pull/1)（`1d50055985c521dde0d784f042b8fbc5fcd6958e`、MIT）。

## 写すときに消したもの

- `ggml/src/ggml-{cuda,cann,et,hexagon,opencl,openvino,rpc,sycl,vulkan,webgpu,metal,virtgpu,zdnn,zendnn}`（KuzuKey は CPU だけを使う）
- `llama.cpp/{docs,pocs,tests,models,gguf-py}`、`.cargo-ok`

## 変えたもの

`llama.cpp/src`（`zenz-hc4` の移植）:

- `models/zenz-hc4.cpp`（新規）: 構造の本体。Engram の表の行番号は、直前の 6 トークンから改造版と同じ式で作る。
- `llama-arch.h` / `llama-arch.cpp`: アーキテクチャ名 `zenz-hc4` とテンソル名。
- `llama-model.cpp`: モデルの生成と RoPE の扱い。
- `models/models.h`: `llama_model_zenz_hc4`。
- `llama-kv-cache.cpp`: `zenz-hc4` は KV の位置をずらせない（Engram が直前のトークンに依存する）。トークンをセルに持つ。

`llama.cpp/ggml/src/ggml-cpu/ggml-cpu.c`: 計算用のスレッドを作れないとき、プロセスを終了させずに、作れた数で計算を続ける（変換サーバーに組み込むため）。

## llama-cpp-2 を上げるとき

新しい版の crate を写し直して上の変更を当て、`crates/server` の実モデルのテスト（`KUZUKEY_MODEL`。[docs/agents/mitsume-model.md](../../docs/agents/mitsume-model.md)）と、言い換えのテストを通す。`engine/rust` の実モデルのテスト（`KUZUKEY_ZENZ_GGUF`）は、今は同梱していない zenz-v3.2-small の GGUF を別に取得したときだけ通せる。
上流が `zenz-hc4` を持ったら、この写しと `[patch.crates-io]` を消し、`.github/dependabot.yml` の除外も戻す。
