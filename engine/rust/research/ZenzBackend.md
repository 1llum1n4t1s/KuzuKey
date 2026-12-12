# ZenzBackend / CZenzBackend / llama.cpp の Rust 置き換え調査

調査日: 2026-12-12。対象: AzooKeyKanaKanjiConverter（コミット 6da8174）。調査と文書作成のみで、コードの移植はしていない。
出典の書き方: `path:line` は `D:\Dev\Kuzukey\engine` からの相対パス。URL は一次資料（crates.io API、docs.rs、GitHub リポジトリ）。

## 0. 結論

- 推奨クレートは `llama-cpp-2`（utilityai/llama-cpp-rs、`llama-cpp-sys-2` を含む）の1つ。
- エンジンが使う llama.cpp の API は小さい。モデル読み込み、トークナイズ、decode、logits 取得、KV キャッシュのシーケンス操作だけで、サンプリングは使わない。`llama-cpp-2` は C API に近い薄い束縛なので、全部を表せる。
- 最大の落とし穴は `llama-cpp-2` の llama.cpp が upstream だという点。Zenz のモデルは azooKey/ensan-hcl の fork にしか無い改造（`gpt2-small-japanese-char` の pre-tokenizer、空白と改行の `[UNK]` 化、特殊トークン ID の固定）に依存している。upstream にはこれが無い（5.1）。
- 対処は未決定。方針は 6 章に選択肢として書いた。決めるには、実際の Zenz GGUF のメタデータ確認が要る（未確認）。

## 1. エンジンが使う llama.cpp の API

C アダプターは `Sources/CZenzBackend/backend.c`（220 行）の 1 ファイルだけ。関数テーブルの定義は `Sources/CZenzBackend/include/AZKNeuralBackend.h:17-37`。Swift 側の呼び出しは `Sources/KanaKanjiConverterModule/ConversionAlgorithms/Zenzai/Zenz/NeuralRuntime.swift`。

| 区分 | 使っている API | 出典 |
|---|---|---|
| 初期化 | `llama_backend_init()`。プロセスで1回だけ（Windows は `InitOnceExecuteOnce`、他は `pthread_once`） | backend.c:42-60 |
| モデル読み込み | `llama_model_default_params()`、`params.use_mmap = true`、`llama_model_load_from_file()`、`llama_model_get_vocab()`、`llama_model_free()` | backend.c:62-89 |
| CPU 専用の指定 | `ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_CPU)` で CPU デバイスだけを `params.devices` に渡し、`n_gpu_layers = 0`、`split_mode = LLAMA_SPLIT_MODE_NONE` | backend.c:66-75 |
| 語彙 | `llama_vocab_n_tokens`、`llama_vocab_bos`、`llama_vocab_eos` | backend.c:91-105 |
| トークナイズ | `llama_tokenize(vocab, text, len, tokens, cap, add_bos, parse_special=false)` | backend.c:107-109 |
| トークン文字列 | `llama_token_to_piece(vocab, token, buf, cap, lstrip=0, special=false)` | backend.c:111-113 |
| コンテキスト | `llama_context_default_params()`。`n_ctx=512`、`n_batch=512`、`n_ubatch=64`、`n_threads` と `n_threads_batch` は呼び出し側の値、`no_perf=true`、`offload_kqv = !cpu_only`、`flash_attn = true`。`llama_init_from_model()`、`llama_free()` | backend.c:115-146 |
| バッチ | `llama_batch_init(512, 0, 1)`、`llama_batch_free()`。トークン、位置、シーケンス ID、`logits` フラグを手で詰め、`llama_decode()`。1 回の上限は 512 トークン | backend.c:35,138,148-162 |
| logits 取得 | `llama_get_logits()` で先頭ポインター（次の decode まで有効） | backend.c:164-166、AZKNeuralBackend.h:15-16 |
| KV キャッシュ | `llama_kv_cache_seq_rm`、`llama_kv_cache_seq_cp`、`llama_kv_cache_seq_pos_max` | backend.c:168-178 |
| 状態の保存 | `llama_state_seq_get_size`、`llama_state_seq_get_data`、`llama_state_seq_set_data`、`llama_synchronize` | backend.c:180-192 |
| GPU オフロード | llama.cpp の既定（`n_gpu_layers` は既定値）に任せる。CPU 専用時だけ上の指定で止める | backend.c:62-75 |
| サンプリング | llama.cpp のサンプラー API は使わない。logits を Swift 側で読み、argmax や補正を自前で行う | Zenz/ZenzPureGreedyDecoder.swift:12-24、Zenz/ZenzCandidateEvaluator.swift:273-380、Zenz/ZenzInputTextGenerator.swift:50-70 |

補足（使い方の意味）。
- 状態の保存系 3 関数は `azk_neural_api_v1` にあるが、Swift 側の呼び出しは `Sources` 全体を検索して見つからなかった。移植時は不要の見込み（ZenzBackend 以外の経路は未確認）。
- 再帰型履歴（`recurrent_history`）が真だと `create_context` は NULL を返す（backend.c:123-125）。Swift 側は常に false を渡す（NeuralRuntime.swift:68）ので使われない。
- シーケンス ID は 2 本使う。`evalSeqId = 0`、`inputPredictionSeqId = 1`（ZenzContext.swift:280-281）。ただし C 側は `n_seq_max` を設定していない（backend.c:116-128、llama.cpp の既定は 1）。b4846 では動いているが、新しい llama.cpp では `n_seq_max >= 2` が要る可能性が高い（8 章、未確認）。
- KV キャッシュの再利用は Swift 側が管理する。前回入力との共通接頭辞を求め、`seq_rm` で後ろを捨て、差分だけ `decode` する（ZenzContext.swift:351-396）。もう一方のシーケンスの接頭辞のほうが長ければ `seq_cp` で複製する（同 363-374）。
- logits は「`logits` フラグを立てたトークンの行だけが詰められる」形で読む。`(i - 1 - logitsStartIndex) * n_vocab` が行の先頭（ZenzCandidateEvaluator.swift:280）。
- スレッド数は `ZenzContext.swift:294-327` で決める。Darwin は性能コア数、それ以外は論理 CPU 数から予約分（8 以上で 2、4 以上で 1）を引き、最大 8。
- 前処理として、空白を U+3000 に、改行を空文字に置換してからトークナイズする（ZenzContext.swift:444-448）。トークナイズ結果が負（失敗）なら `[BOS]` だけを返す（同 454-456）。EOS は Swift 側で後ろに足す（同 460-462）。

## 2. llama.cpp のリンクと版

### Package.swift
- `Package.swift:161-168`（Linux と Windows）: `.systemLibrary(name: "llama.cpp")` と、`CZenzBackend` ターゲットが `llama.cpp` に依存し、`.linkedLibrary("llama", .when(platforms: [.linux, .windows], traits: zenzTraits))` を付ける。C 側の `AZK_ZENZ_BACKEND_ENABLED` はトレイト `Zenzai` / `ZenzaiCPU` のときだけ定義（同 166）。
- トレイトは `Zenzai` と `ZenzaiCPU`（`Package.swift:204-208`）。どちらかが有効なときだけ C++ 相互運用を有効化（同 11）。`ZenzaiCPU` は `cpuOnly = true`（NeuralRuntime.swift:35-41）。
- `Sources/llama.cpp/module.modulemap:1-10` が llama.h・ggml.h・ggml-alloc.h・ggml-backend.h を公開し、`link "llama"` を持つ。ヘッダーはリポジトリに同梱（`Sources/llama.cpp/`）。
- `backend.c` の include は、バンドル版（`AZK_ZENZ_BUNDLED_LLAMA`、`AZK_REVISION "b4846"`）、Apple の framework 版、`../llama.cpp/llama.h`（Linux と Windows）の 3 通り（backend.c:11-26）。

### Windows の入手方法
- `Docs/about_windows_support.md:3-17`: ユーザーが fork をビルドして `llama.dll` と `llama.lib` を用意する。`git clone -b ku-nlp/gpt2-japanese-char https://github.com/ensan-hcl/llama.cpp.git`、`cmake -B build -DBUILD_SHARED_LIBS=ON`、`cmake --build build --config Release`。CUDA は `-DLLAMA_CUDA=ON`（同 19-20。現行の ggml では `GGML_CUDA` が正しい名前の可能性があり、旧記述の見込み。未確認）。
- 理由は、Swift の clang が `.cu` をビルドできず C++ 相互運用に載せられないので、外部 DLL にした（同 7）。
- `llama.lib` は `Package.swift` と同じフォルダーに置き、`llama.dll` は実行時の DLL 検索パスに置く（同 30-32）。
- Docs の `zenzai.md:34` は「Linux・Windows でも CUDA で動く」と書く。`Docs/ZenzBackend.md:25` は「Linux・Windows では既存のシステムライブラリを C ABI 経由で使う」と書く。

### 版
- Apple 向けの xcframework: 固定のコミット `10131b23ee0dbd9d03dfc618cec9fe3402919277`（azooKey/llama.cpp、`Native/ZenzBackend/build-xcframework.sh:12,19`）。リビジョン文字列は b4846（backend.c:15、`Docs/ZenzBackend.md:8,10`）。
- このコミットは 2025-03-10 の `ci: remove for hip`。upstream（ggml-org/llama.cpp）との共通祖先は 2025-03-06、fork 側は 7 コミット先行、upstream 側は大きく先行している（GitHub compare API: https://api.github.com/repos/azooKey/llama.cpp/compare/ggml-org:llama.cpp:master...10131b23ee0dbd9d03dfc618cec9fe3402919277 の結果。status=diverged）。
- Windows は版を固定していない。`ensan-hcl/llama.cpp` の `ku-nlp/gpt2-japanese-char` ブランチを取る指示で、調査時点の先頭は 6b862f4（`Merge pull request #4 from fkunn1326/ku-nlp/gpt2-japanese-char`、https://api.github.com/repos/ensan-hcl/llama.cpp/branches/ku-nlp/gpt2-japanese-char）。同梱の `Sources/llama.cpp/llama.h` は `llama_kv_cache_seq_rm`（657 行）・`llama_model_load_from_file`（422）・`bool flash_attn`（345）を持つので、b4846 前後の API。
- `Native/ZenzBackend/CMakeLists.txt:8-21,33` は Apple 専用で、Metal を有効にし、`GGML_NATIVE=OFF`、`GGML_OPENMP=OFF` などを指定している。Windows の経路には使われない。

## 3. 候補クレートの比較

調査はすべて 2026-12-12 時点。クレートの日付と版は crates.io API（https://crates.io/api/v1/crates/<name>）、ソースは GitHub。

| 項目 | llama-cpp-2（utilityai） | llama_cpp（edgenai） | 参考: candle-core / ort |
|---|---|---|---|
| 最終リリース | 0.1.161（2026-11-03）。リポジトリの main は 0.1.162、最終 push 2026-12-11 | 0.3.2（2024-04-29）。リポジトリの最終コミットも 2024-04-29 | 0.11.1（2026-10-31）/ 2.0.0-rc.15（2026-10-19） |
| ライセンス | MIT OR Apache-2.0（crates.io。リポジトリは Apache-2.0 と表示） | MIT OR Apache-2.0 | MIT OR Apache-2.0 |
| 取り込む llama.cpp | upstream のサブモジュール。main の gitlink は 1579b02（2026-12-04 の upstream コミット） | `thirdparty/llama.cpp` は 60cdf40（2024-04 時点の古い版） | llama.cpp ではない |
| 設計 | C API にごく近い束縛。README が「できるだけ最新に追従し、semver は意味を持たない」と書く | 高水準（`LlamaModel`、`LlamaSession`、`CompletionHandle`、サンプラー）。生の logits とバッチは公開しているか不明 | - |
| 状態 | 活発 | 事実上停止 | - |

### 3.1 llama-cpp-2 が、エンジンの各 API をどう表せるか

出典の記号: [P]=model/params.rs・context/params.rs（docs.rs 0.1.161）、[K]=context/kv_cache.rs、[V]=vocab.rs（リポジトリの main）、[B]=llama_batch.rs、[C]=context.rs（docs.rs の LlamaContext）。URL は次のとおり。
- docs.rs: https://docs.rs/llama-cpp-2/0.1.161/llama_cpp_2/model/params/struct.LlamaModelParams.html、https://docs.rs/llama-cpp-2/0.1.161/llama_cpp_2/context/params/struct.LlamaContextParams.html、https://docs.rs/llama-cpp-2/0.1.161/llama_cpp_2/context/struct.LlamaContext.html
- ソース: https://github.com/utilityai/llama-cpp-rs/tree/main/llama-cpp-2/src （`vocab.rs`、`llama_batch.rs`、`context/kv_cache.rs`、`llama_backend.rs`、`model.rs`）

| エンジンの使い方 | llama-cpp-2 | 判定 |
|---|---|---|
| `llama_backend_init` | `LlamaBackend::init()`（llama_backend.rs:45。プロセスで1回） | 可 |
| `llama_model_load_from_file`、`use_mmap` | `LlamaModel::load_from_file(&backend, path, &params)`、`with_use_mmap(bool)` [P] | 可 |
| CPU デバイス限定 | `with_devices(&[usize])`（デバイスのインデックス指定。`Result` を返す）、`with_n_gpu_layers(0)`、`with_split_mode(LlamaSplitMode::None)` [P] | 可。CPU デバイスの添字を取る方法は未確認（`ggml_backend_dev_by_type` の直接対応が見当たらない）。`n_gpu_layers = 0` と、CPU のみビルドのどちらかで代替できる |
| 語彙数、BOS、EOS | `LlamaVocab::n_tokens()`、`bos()`、`eos()`（vocab.rs:52,96,102）。`LlamaModel::vocab()` で取る（model.rs）。`LlamaModel::n_vocab()` も有り | 可 |
| `llama_tokenize` | `LlamaVocab::tokenize(&[u8], add_special, parse_special) -> Vec<LlamaToken>` と `tokenize_into`（vocab.rs:222,240）。エンジンと同じ `parse_special=false` を渡せる。失敗時の負値は `Vec` 版では表に出ない（`tokenize_into` の戻り値で確認する必要あり。未確認） | 可 |
| `llama_token_to_piece` | `LlamaVocab::token_to_piece(...)`、`token_to_piece_into`（vocab.rs:425,482）。`lstrip` と `special` の引数の対応は未確認 | 可 |
| コンテキスト生成 | `LlamaModel::new_context(&backend, params)`。`with_n_ctx(Some(512))`、`with_n_batch`、`with_n_ubatch`、`with_n_threads`、`with_n_threads_batch`、`with_no_perf`、`with_offload_kqv`、`with_n_seq_max` [P] | 可 |
| `flash_attn = true` | 現在の版は bool でなく `with_flash_attention_policy(llama_flash_attn_type)`（値は未確認の `LLAMA_FLASH_ATTN_TYPE_ENABLED` 相当）[P] | 可（名前と値が変わった） |
| バッチ | `LlamaBatch::new(n_tokens, n_seq_max)`、`add(token, pos, &[seq_ids], logits: bool)`、`clear()`（llama_batch.rs:147,56,41）。`LlamaContext::decode(&mut batch)` [C] | 可。エンジンの「`logits_start` 以降だけ logits を立てる」は `add` の `logits` 引数で再現できる |
| logits 取得 | `LlamaContext::get_logits() -> &[f32]`（直近の decode で logits を立てたトークンの行を詰めたもの）、`get_logits_ith(i)` [C] | 可。ただし並びの確認が要る（8 章） |
| `seq_rm`、`seq_cp`、`seq_pos_max` | `kv_cache_seq_rm(seq, Option<u32>, Option<u32>) -> Result<(), _>`、`kv_cache_seq_cp(src, dst, p0, p1)`、`kv_cache_seq_pos_max(seq) -> i32` [K]。`kv_cache_seq_rm` は内部で新 API `llama_memory_seq_rm` を呼び（kv_cache.rs:220-221）、失敗（false）を `Err(PartialSequenceRemovalFailed)` にする | 可。C 版は bool を返し、エンジンは戻り値を捨てている（NeuralRuntime.swift:98-101）ので、Rust では `Err` を無視する扱いになる |
| 状態の保存 | `state_seq_get_size_ext`、`state_seq_get_data_ext`、`state_seq_set_data_ext`、`state_seq_get`、`state_seq_set` [C] | 可（使わない見込み） |
| サンプリング | エンジンは使わない | 不要 |
| `llama_synchronize` | 専用のラッパーは未確認 | 不要の見込み（`write_state` 内だけで使い、`write_state` 自体が未使用） |

### 3.2 Windows x64 でのビルド

出典: https://github.com/utilityai/llama-cpp-rs/blob/main/llama-cpp-sys-2/build.rs と https://github.com/utilityai/llama-cpp-rs/blob/main/llama-cpp-sys-2/Cargo.toml 、https://github.com/utilityai/llama-cpp-rs/blob/main/llama-cpp-2/Cargo.toml 。

- 仕組み: `cmake` クレートで同梱の llama.cpp を CMake ビルドし、`OUT_DIR` のライブラリをリンクする。既定は静的。`dynamic-link` か `LLAMA_BUILD_SHARED_LIBS=1` で共有ライブラリにできる。
- 事前に必要なもの: CMake、C/C++ コンパイラ（MSVC など）。`GGML_*` と `CMAKE_*` の環境変数は CMake に渡される。`LLAMA_STATIC_CRT` で静的 CRT を選べる。`target-cpu=native` なら `GGML_NATIVE=ON`、そうでなければ avx2、fma などの個別指定。
- feature（`llama-cpp-2/Cargo.toml` の `[features]`。既定は `openmp`、`android-shared-stdcxx`、`common`）:
  - CPU のみ: 既定のまま。`openmp` を外して OpenMP 依存を避けることもできる。`common`（JSON スキーマの文法変換用）はエンジンに不要なので外せる。
  - CUDA: `cuda`（`GGML_CUDA=ON`）、`cuda-no-vmm`。Windows では `cudart`、`cublas`、`cublasLt` を動的リンクし、CUDA Toolkit と `CUDA_PATH` が要る。
  - Vulkan: `vulkan`（`GGML_VULKAN=ON`）。Windows では `VULKAN_SDK\Lib` の `vulkan-1` にリンクする。Vulkan SDK が要る。
  - その他: `metal`、`opencl`、`rocm`、`mkl`、`webgpu`、`dynamic-backends`、`system-ggml`。
- ソースを調べて分かったこと: 実行時に GPU/CPU を切り替える `dynamic-backends`（`load_backends()` など）がある。CPU/GPU の両対応を 1 つのバイナリで配るときの候補。

### 3.3 llama_cpp（edgenai）を推奨しない理由
- 最終リリースが 2024-04-29 で止まり、取り込んでいる llama.cpp は 2024-04 時点（`thirdparty/llama.cpp` の sha 60cdf40）。エンジンが使う `llama_model_get_vocab` などの新しい API の世代より前で、`gpt2` BPE の扱いも古い。（https://crates.io/api/v1/crates/llama_cpp、https://api.github.com/repos/edgenai/llama_cpp-rs/contents/crates/llama_cpp_sys/thirdparty）
- docs.rs の概要（https://docs.rs/llama_cpp/0.3.2/llama_cpp/）は高水準 API（`LlamaSession`、`CompletionHandle`、サンプラー）が中心。バッチ単位の logits 取得とシーケンス単位の KV 操作が公開されているかは、この概要からは分からなかった（未確認）。

### 3.4 他の有力候補（参考）
- `candle-core`（huggingface/candle、0.11.1）と `ort`（2.0.0-rc.15）は llama.cpp を使わない別実装。Zenz は GGUF（GPT-2 系）で配布されているので、そのまま使うなら `llama-cpp-2` が最短。ONNX や candle へ移すには、モデルの再変換と数値の一致確認が要る。本調査では採用候補にしていない。（https://crates.io/api/v1/crates/candle-core、https://crates.io/api/v1/crates/ort。API の詳細は未調査）

## 4. 推奨

`llama-cpp-2` を使う。理由は次のとおり。
1. エンジンが使う API（モデル読み込み、`tokenize`、`LlamaBatch`、`decode`、`get_logits`、`kv_cache_seq_*`、スレッド・オフロード指定）を、すべて薄い束縛で表せる（3.1）。
2. 最終リリースが 2026-11-03、リポジトリの最終 push が 2026-12-11 で、保守が活発。edgenai 版は 2024-04 で停止している（3 章の表）。
3. MIT OR Apache-2.0。llama.cpp 本体（MIT）と合わせて配布条件が緩い。
4. CPU、CUDA、Vulkan を feature で切り替えられる（3.2）。Windows でビルドするには CMake と C/C++ ツールチェーンが要る。

ただし、未解決の前提がある。`llama-cpp-2` が取り込む llama.cpp は upstream で、Zenz のトークナイザー改造を含まない（5.1）。この点を解決しない限り、推奨は「使える可能性が高い」にとどまる。

## 5. 移植時の意味上の落とし穴

### 5.1 トークナイザー（最重要）
- azooKey fork の `ebfced6c5`（2025-02-26、`feat: add support for gpt2-small-japanese-char`）が、upstream に無い次の変更を入れている（https://api.github.com/repos/azooKey/llama.cpp/commits/ebfced6c5）。
  - `tokenizer.ggml.pre == "gpt2-small-japanese-char"` を認識する（無いと `unknown pre-tokenizer type` で例外）。`src/llama-vocab.cpp` の `LLAMA_VOCAB_PRE_TYPE_GPT2_SMALL_JAPANESE_CHAR`。
  - BPE の出力で、`"\u010A"`（U+000A の写像）と `"\u0120"`（U+0020 の写像）を `[UNK]` に置き換える。
  - `tokenizer.ggml.model == "gpt2"` のときの特殊トークン ID を `unk=0`、`pad=1`、`bos=2`、`eos=3` に固定する。upstream の既定は BOS=EOS=11、UNK と PAD は無し。
- upstream の `src/llama-vocab.cpp`（調査時点の master）に `japanese-char` の文字列は 0 件だった（取得して grep。https://api.github.com/repos/ggml-org/llama.cpp/contents/src/llama-vocab.cpp）。つまり、`llama-cpp-2` の同梱 llama.cpp では、モデルの `tokenizer.ggml.pre` の値次第で読み込みに失敗するか、別の分割になる。
- `llama-cpp-2` の gitlink を fork に差し替えた版の維持は、upstream との差が大きい（fork の共通祖先は 2025-03-06。以後の upstream の変更は多数。例: 1 年近い API 変更）。
- 注意: 実際の Zenz GGUF の `tokenizer.ggml.pre` と `tokenizer.ggml.model` の値は未確認（調査環境に `zenz*.gguf` が無かった。`es` で検索）。
- 前処理（空白を U+3000、改行を削除）はエンジン側で行っているので、Rust 側にも同じ処理を移す（ZenzContext.swift:444-448）。この前処理があるので、`[UNK]` 化の分岐は通常の入力では踏まれない可能性が高いが、未確認。

### 5.2 特殊トークンと BOS/EOS
- `llama_tokenize` の `add_special` は BOS を付ける指定で、`parse_special=false` により、本文中の `[BOS]` などの文字列を特殊トークン化しない（backend.c:107-109）。Rust でも `tokenize(text, add_special, false)` を同じに渡す。
- EOS はトークナイザーでなく Swift 側で明示的に追加する（ZenzContext.swift:460-462）。移植でも同じにする。
- トークナイズ失敗時の挙動（`[BOS]` だけを返す、ZenzContext.swift:454-456）は、`llama_tokenize` の負値返却（バッファ不足）に依存する。Rust の `tokenize`（`Vec` を返す版）では内部でバッファを伸ばすと思われるが、挙動は未確認。エンジンの容量は `utf8Count + (add_bos ? 1 : 0)` で、これを超えるトークン数は出ない前提（同 450-451）。
- `token_to_piece` はバッファ不足で負値を返し、必要長が `-n`（ZenzContext.swift:467-487）。Rust の版は内部で再試行するか確認が要る。出力はバイト列で、UTF-8 として不完全な場合がある（`decodeTokens` は全トークンのバイトを連結してから UTF-8 に変換している、同 438-442）。Rust でも連結後に変換する。

### 5.3 logits の並びと再現性
- 行の並び: logits フラグを立てたトークンだけが詰まって返り、`(i - 1 - logitsStartIndex) * n_vocab` で索引する（ZenzCandidateEvaluator.swift:280）。Rust の `get_logits()` が同じ詰め方で全行を返すか（スライス長が `n_outputs * n_vocab` か）は未確認。`get_logits_ith(i)` の `i` は「バッチ内のトークン添字」で、未設定の行に触れると panic する（docs.rs の説明）。
- logits は decode ごとに上書きされる（AZKNeuralBackend.h:15-16）。Rust では借用が decode の `&mut` と衝突するので、必要な行をコピーしてから次の decode に進む設計にする。
- 浮動小数: logits は float32。エンジンは softmax を取らず、logits のまま比較している箇所がある（ZenzCandidateEvaluator.swift:379「softmax の正規化項は両辺で相殺される」）。argmax は同点のときの選び方がループ順に依存する（ZenzPureGreedyDecoder.swift:22-24）ので、Rust でも同じ順序と比較（`<`）にそろえる。
- 版が違えば数値も違う。b4846 から約 1 年分の ggml/CPU カーネルの変更があり、同じモデルと入力でも logits の下位桁は変わりうる。完全一致を前提にした期待値テストは書かず、許容誤差付き、または上位候補の一致で比較する。
- CPU と GPU: CUDA や Vulkan は量子化・行列積の演算順が CPU と違い、logits が少しずれる。エンジンも `ZenzaiCPU`（CPU 専用）と `Zenzai`（GPU 可）を分けている（Package.swift:204-208、NeuralRuntime.swift:35-41）。再現性が要る検証は CPU 固定で行う。
- `flash_attn = true`、`n_ubatch = 64`、`offload_kqv` の設定は演算順と数値に影響する。Rust 側で同じ値を指定する。

### 5.4 スレッド数
- エンジンは `n_threads = n_threads_batch = inferenceThreadCount`（ZenzContext.swift:294-327、backend.c:119-120）。Rust でも同じ式にして `with_n_threads`、`with_n_threads_batch` に渡す。
- Windows には性能コアの取得（Darwin の `sysctl`）が無く、フォールバック式（論理 CPU 数から予約を引き、最大 8）になる（同 307-327）。ハイブリッド CPU（P コアと E コア）では最適でない可能性がある。要計測。
- `llama-cpp-2` の既定機能 `openmp` は、ggml の CPU スレッドプールと OpenMP の両方が入る構成にならないか確認が要る（`GGML_OPENMP` の影響は未確認）。エンジンの Apple 版は `GGML_OPENMP=OFF`（CMakeLists.txt:14）。

### 5.5 コンテキストとシーケンス
- `n_ctx=512` は 2 本のシーケンスで共有される（統一 KV）。`n_seq_max` を設定しないと、新しい llama.cpp ではシーケンス ID 1 の使用が失敗する可能性が高い（既定値が 1 のため。未確認）。Rust では `with_n_seq_max(2)` を指定し、`LlamaBatch::new(512, 2)` のように作る（バッチの `n_seq_max` は 1 トークンあたりの所属シーケンス数で別の意味。エンジンは `llama_batch_init(512, 0, 1)`、backend.c:138）。
- `decode` は 1 回 512 トークンまで（backend.c:149）。超える入力は呼び出し側で分割するか、事前に弾く。
- 新しい llama.cpp では、KV 操作の API 名が `llama_kv_cache_*` から `llama_memory_*` に変わっている（`llama-cpp-2` の kv_cache.rs:220-221 が `llama_memory_seq_rm` を呼ぶ）。意味は同じ見込みだが、部分的な削除が失敗するモデル（再帰型や SWA）では `false` が返る。GPT-2 系では通常問題にならない。
- コンテキストの再生成（`resetContext`、ZenzContext.swift:346-349）は、KV と前回入力の記録を同時に捨てる。Rust でも両方を同じ単位で破棄する。

### 5.6 GPU
- 既定（`Zenzai`）では llama.cpp の既定に任せて GPU に載せる。`Zenzai` の Windows 版は CUDA の DLL を前提にしている（`Docs/about_windows_support.md`）。Rust では feature で CUDA か Vulkan を選ぶ。両方を 1 つのバイナリにするなら `dynamic-backends` を検討する。
- CPU 専用（`ZenzaiCPU`）は `devices` を CPU のみにして `n_gpu_layers=0`、`offload_kqv=false`（backend.c:62-75,122）。Rust では同等の指定（`with_n_gpu_layers(0)`、`with_offload_kqv(false)`）に加え、CPU のみの feature でビルドすれば確実。

## 6. 方針の選択肢（未決定。親の判断が要る）

トークナイザーの改造（5.1）の扱いが、推奨クレートの使い方を左右する。

- A. Rust 側でトークナイズする。Zenz は文字単位の語彙なので、GGUF から語彙（`tokenizer.ggml.tokens`）を読み、自前の変換（前処理、BPE の merges、`[UNK]` 規則、BOS/EOS の付与）で ID 列を作り、`llama-cpp-2` には ID 列だけを渡す。upstream の llama.cpp を使えるが、モデル読み込み時に `tokenizer.ggml.pre` が未知だと例外になるので、Zenz の GGUF の値の確認が必要。ID の一致は fork の出力を正としてテストする。
- B. `llama-cpp-sys-2` を fork し、llama.cpp のサブモジュールを azooKey fork（または最新 upstream に fork の差分を当てたもの）に差し替える。トークナイズも llama.cpp に任せられるが、保守負担が増える。
- C. upstream に `gpt2-small-japanese-char` の対応を提案する、または GGUF の変換をやり直して upstream の pre-tokenizer 名（`gpt2` など）に合わせる。モデル配布側の変更が要る。

優先順の見立て: まず Zenz の GGUF を 1 つ取り、`tokenizer.ggml.model`、`tokenizer.ggml.pre`、特殊トークン ID、語彙数を確認する。それで A の可否が決まる。

## 7. 参照した出典の一覧
- エンジン側: `Package.swift`、`Sources/CZenzBackend/backend.c`、`Sources/CZenzBackend/include/AZKNeuralBackend.h`、`Sources/llama.cpp/module.modulemap`、`Sources/llama.cpp/llama.h`、`Native/ZenzBackend/CMakeLists.txt`、`Native/ZenzBackend/build-xcframework.sh`、`Docs/about_windows_support.md`、`Docs/ZenzBackend.md`、`Zenz/NeuralRuntime.swift`、`Zenz/ZenzContext.swift`、`Zenz/ZenzCandidateEvaluator.swift`、`Zenz/ZenzPureGreedyDecoder.swift`、`Zenz/ZenzInputTextGenerator.swift`
- crates.io API: https://crates.io/api/v1/crates/llama-cpp-2 、/llama-cpp-sys-2 、/llama_cpp 、/llama_cpp_sys 、/candle-core 、/ort
- docs.rs: https://docs.rs/llama-cpp-2/0.1.161/llama_cpp_2/ （`context::LlamaContext`、`context::params::LlamaContextParams`、`model::params::LlamaModelParams`）、https://docs.rs/llama_cpp/0.3.2/llama_cpp/
- GitHub: https://github.com/utilityai/llama-cpp-rs （`llama-cpp-2/Cargo.toml`、`llama-cpp-sys-2/Cargo.toml`、`llama-cpp-sys-2/build.rs`、`llama-cpp-2/src/{vocab.rs,llama_batch.rs,llama_backend.rs,model.rs,context/kv_cache.rs}`、`.gitmodules`）、https://github.com/edgenai/llama_cpp-rs 、https://github.com/azooKey/llama.cpp 、https://github.com/ensan-hcl/llama.cpp 、https://github.com/ggml-org/llama.cpp

## 8. 未確認点（まとめ）
1. 実際の Zenz GGUF の `tokenizer.ggml.model`、`tokenizer.ggml.pre`、特殊トークン ID。upstream の llama.cpp で読み込めるか。
2. `llama-cpp-2` の `get_logits()` が、logits を立てた行だけを詰めた全行を返すか（スライス長）。
3. `llama-cpp-2` の `LlamaVocab::tokenize` / `token_to_piece` が、バッファ不足と失敗をどう扱うか（`tokenize_into` の戻り値の意味）。docs.rs の 0.1.161 では `LlamaVocab` のページが取得できず、リポジトリの main（0.1.162）のソースで確認した。0.1.161 との差は未確認。
4. CPU デバイスだけを選ぶ指定（`ggml_backend_dev_by_type` 相当）を `llama-cpp-2` で直接できるか。
5. 新しい llama.cpp で `n_seq_max=1` のままシーケンス ID 1 を使うと失敗するか（実機で確認する）。
6. 実測が要るもの: Windows のスレッド数の最適値、CUDA/Vulkan と CPU の logits の差、b4846 と新しい llama.cpp の logits の差。
7. `Docs/about_windows_support.md` の `-DLLAMA_CUDA=ON` が現行の ggml で有効かどうか。
8. ZenzBackend の状態保存 3 関数（`state_size`、`read_state`、`write_state`）の呼び出し元が、Sources 全体を通して無いこと（Swift 側の検索結果は 0 件だったが、別ターゲットや将来用の経路は未確認）。
9. `llama_cpp`（edgenai）の高水準 API が生の logits・バッチ・KV のシーケンス操作を公開しているか。
10. `candle-core` や `ort` による代替の実現性（本調査の対象外）。
