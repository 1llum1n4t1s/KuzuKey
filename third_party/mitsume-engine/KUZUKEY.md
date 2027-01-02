# KuzuKey 用の mitsume-engine

[sizumita/mitsume-engine](https://github.com/sizumita/mitsume-engine) の `9177a4df5e5503566304d26b442b95dccdca3b86` から、CPU での変換に要るもの（`mitsume-core`・`mitsume-ggml`）を写したもの（`engine/rust/DECISIONS.md` の ADR-068）。
ライセンスは Apache License 2.0（`LICENSE`）。単漢字・記号の表の表示は `mitsume-core/data/*.LICENSE`。`SudachiDict-LEGAL.txt` はモデルの辞書（`lexicon.dict`）の元の SudachiDict の表示で、`scripts/Build-Model.ps1` が `Model\LICENSE.txt` に入れる。

## 写すときに消したもの

- `mitsume-ggml` の `ffi.rs`・評価用のバイナリ・`CMakeLists.txt` と、元が使う ggml 1.2.0（`4b326040f9303c302abf1ab9703261be2286b167`）
- `mitsume-ggml` の `lib.rs` の末尾のテスト（GPU と f16 のモデルが要る）

## 変えたもの

- ggml は `third_party/llama-cpp-sys-2` のものを使う（2 つの ggml を 1 つの exe に入れると記号が重なるため）。`build.rs` が `cpp` をそのヘッダーでコンパイルする。
- `libc` の型を `std::ffi` にし、`Cargo.toml` を書き直した。
- `GgmlRuntime::open(モデル, 共有, 設定)`: 辞書と語彙（`lexicon.dict`・`english.dat`・`vocab.json`）を、nano と medium で共有するフォルダーから読む。
- `GgmlRuntime::set_rev_gate`: 逆向きの計算をする条件を、変換ごとに変える。
- C++ の例外（メモリ不足など）を、計算用のスレッドと `mg_*` の関数の中で受け止め、失敗として返す。Rust へ抜けると、プロセスごと終了するため。`FastThreadPool` と重みの量子化のスレッドを作れないときは、作れた数で計算する（ggml 自身のスレッドプールは上流のままで、作れないと終了する）。`build.rs` の `/EHs` もこのため。

## 上げるとき

新しいコミットを写し直して上の変更を当て、[docs/agents/mitsume-model.md](../../docs/agents/mitsume-model.md) のとおり確かめる。
