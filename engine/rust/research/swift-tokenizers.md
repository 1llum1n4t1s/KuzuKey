# swift-tokenizers (Tokenizers / Hub / Transformers) の Rust 置き換え調査

対象コミット: AzooKeyKanaKanjiConverter 6da8174。調査日 2026-12-12。
結論を先に書く。**Hugging Face `tokenizers` クレート 0.23.2（`default-features = false, features = ["onig"]`）で `tokenizer.json` を読み、その外側に Swift 実装固有の挙動を再現する薄いラッパーを書く。`hf-hub` は不要。**
ただし素の `tokenizers` と Swift の出力は一致しない箇所がある（後述「落とし穴」の 1〜3）。

## 1. エンジンが使っている API

### 1.1 依存の宣言
- `Package.swift:20` で `ensan-hcl/swift-tokenizers` (from 0.0.1)、`Package.swift:24` で製品 `Transformers` を `EfficientNGram` ターゲットへ。`Package.swift:48` で `tokenizer` フォルダーをリソースとして同梱。
- `Package.swift:20-25` は条件なし。Windows を含む全プラットフォームで依存に入る（SwiftyMarisa の `Package.swift:27-31` のような除外はない）。
- 実際に import しているのは `Hub` と `Tokenizers` だけ（`Sources/EfficientNGram/Tokenizer.swift:2-3`）。製品名 `Transformers` はターゲット `Tokenizers` を公開する名前（swift-tokenizers `Package.swift` の `.library(name: "Transformers", targets: ["Tokenizers"])`、https://github.com/ensan-hcl/swift-tokenizers/blob/4a606f66e0cc4d7d9f0197649e812f7fc86a4c34/Package.swift ）。
- ensan-hcl/swift-tokenizers は huggingface/swift-transformers のフォーク（GitHub API の `fork: true`、`parent: huggingface/swift-transformers`）。タグは v0.0.1 のみ（= 4a606f6、最終 push 2025-04-26）、ライセンス Apache-2.0。以降の根拠は全てこのコミットのソース。エンジン側に `Package.resolved` は無いので、実際に解決されるコミットは未確認（v0.0.1 以外のタグが無いので 4a606f6 とみなした）。

### 1.2 `ZenzTokenizer`（`Sources/EfficientNGram/Tokenizer.swift`）
| 行 | 内容 | 使っている Swift API |
|---|---|---|
| 37 | `Bundle.module.resourceURL!/tokenizer` から読む（ビルド成果物に同梱） | SwiftPM リソース |
| 38-40 | `HubApi.shared.configuration(fileURL:)` で `tokenizer_config.json` と `tokenizer.json` をローカルから読む | Hub |
| 41 | `AutoTokenizer.from(tokenizerConfig:tokenizerData:)` | Tokenizers |
| 46-72 | `encode`: 既定で Unicode スカラー単位の高速経路。スカラー毎に `encodeSlow` して結果を `[UInt32: [Int]]` にキャッシュし連結 | `Tokenizer.encode(text:)` |
| 74-76 | `decode(tokens:)` | `Tokenizer.decode(tokens:)` |
| 77-82 | `startTokenID`/`endTokenID` は `bosTokenId!`/`eosTokenId!` | `bosTokenId` `eosTokenId` |
| 83-86 | `vocabSize` は 6000 のハードコード（`// FIXME`） | なし |

**Hub でのダウンロードは無い。** `HubApi.shared` は設定ファイルのローカル読み出しにしか使っていない。`configuration(fileURL:)` は `Data(contentsOf:)` → `JSONSerialization` → `Config`（https://github.com/ensan-hcl/swift-tokenizers/blob/4a606f66e0cc4d7d9f0197649e812f7fc86a4c34/Sources/Hub/HubApi.swift#L103-L108 ）。`HubApi.init` は HF トークンの環境変数読み取りと `Documents/huggingface` の URL 計算をするだけでディスクには触れない（同 L19-L29）。チャットテンプレート（Jinja）・モデルダウンロード・`LanguageModelConfigurationFromHub` は使っていない。

### 1.3 呼び出し元
- 学習: `Trainer.swift:211`（`startTokenID` を n-1 個 + 文 + `endTokenID`）、`:221`（`encode`）、`:531` `:562`（`ZenzTokenizer()`）
- 推論: `Inference.swift:63,122,163-167`（`vocabSize`）、`:135`（start ID 詰め）、`:201`（`encode`）、`:227`（`endTokenID` 判定）、`:241`（`decode`）
- 変換器本体: `KanaKanjiConverter.swift:164`、`ZenzCompatibleInputLanguageModelContext.swift:51-61`（`encodeRaw` と `tokenToSingleCharacter`＝`decode([id])` が `Character` 1 個か）、`ZenzaiTypoCandidateGenerator.swift:722`
- `Inference.swift:2,243-263`: Marisa が使えない（Windows など）と `EfficientNGram` は一様分布 1/6000 を返すモックになる。トークナイザー自体は `Tokenizer.swift` に `#if` が無く常にコンパイルされる。
- 既存テスト（移植時の期待値に使える）: `Tests/EfficientNGramTests/EfficientNGramTests.swift:8-13`（`"これは日本語です"` → `[268, 262, 253, 304, 358, 698, 246, 255]`、decode で往復）、`:114-163`（vocab 全 ID の `decode([id])`）、`:165-185`（高速経路とスロー経路の一致）。

### 1.4 同梱データ（`Sources/EfficientNGram/tokenizer/`）
出典は ku-nlp/gpt2-small-japanese-char、CC BY-SA 4.0（同フォルダーの `README.md`）。`tokenizer.json` を実測した内容:
- `model.type = BPE`、vocab 6000、merges 5764（`[a, b]` 配列形式）、`unk_token = null`、`fuse_unk = false`、`byte_fallback = false`、`ignore_merges = false`、dropout null
- `normalizer = null`、`pre_tokenizer = ByteLevel(add_prefix_space=false, use_regex=true)`、`post_processor = ByteLevel`、`decoder = ByteLevel`、truncation/padding なし
- added_tokens 4 個: `[UNK]=0` `[PAD]=1` `<s>=2` `</s>=3`（すべて special）
- `tokenizer_config.json`: `tokenizer_class = GPT2Tokenizer`、`unk_token = "[UNK]"`、`bos_token = "<s>"`、`eos_token = "</s>"`、`clean_up_tokenization_spaces = true`、`add_bos_token = false`
- vocab に**存在しないバイト文字**が 24 個ある。対応バイトは `0x04 0x0A 0x0D 0x11 0x16-0x19 0x20 0xC0 0xC1 0xF2 0xF4-0xFF`。つまり**半角スペース(0x20)・改行(0x0A)・CR(0x0D)・一部の制御文字・U+80000 以降の一部の面(0xF2/0xF4 始まり)**はトークン化できない文字。

## 2. Swift 側の実際の挙動（ソースから読んだもの）

ソース: https://github.com/ensan-hcl/swift-tokenizers/blob/4a606f66e0cc4d7d9f0197649e812f7fc86a4c34/Sources/Tokenizers/
- `Tokenizer.swift:374-380` `encode` = `postProcess(tokenize(...))` → 各文字列を `convertTokenToId($0)!`。`:359-371` `tokenize` は added token（`[UNK]` `<s>` など）を正規表現で先に切り出し、残りを `normalize`→`preTokenize`→モデル。
- `PreTokenizer.swift:175-198` ByteLevel: `String.ranges(of:)`（`:270-279` の `range(of:options:.regularExpression)`＝Foundation の ICU 正規表現）で GPT-2 の正規表現 `'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+(?!\S)|\s+` に分割し、UTF-8 バイトを GPT-2 のバイト→文字表に写す。
- `PostProcessor.swift:81-84` ByteLevel は何も足さない（BOS/EOS は付かない）。
- `BPETokenizer.swift:132-177` `bpe`: ペアは `bpeRanks` の最小順位から結合。ランクは全て異なるので `Set` の列挙順に依存しない（決定的）。
- `BPETokenizer.swift:96-98` `convertTokenToId` は語彙に無ければ `unknownTokenId`（設定の `unk_token="[UNK]"` → ID 0）を返す。`:179-191` `tokenize` は BPE 結果が語彙に無い（= `unknownTokenId` と等しい）とき `hexaEncode`（`:112-118`、`<0xNN>` 文字列を UTF-8 バイト毎に作る）に落ちる。`<0xNN>` は語彙に無いのでさらに ID 0（`[UNK]`）になる。
- `Tokenizer.swift:382-396` `decode`: ID→トークン文字列（未知 ID は `compactMap` で捨てる）→ByteLevel デコーダ→連結→`cleanUp`。`Tokenizer.swift:328-342` `cleanUp` は `clean_up_tokenization_spaces=true` なので `" ."→"."` `" ?"→"?"` `" !"→"!"` `" ,"→","` `" ' "→"'"` `" n't"→"n't"` `" 'm"` `" 's"` `" 've"` `" 're"` を置換する。
- `Decoder.swift:100-` ByteLevel デコーダは `String(decoding: bytes, as: UTF8.self)`（不正 UTF-8 は U+FFFD に置換）。特殊トークン（added token）は区切って別扱い。

## 3. Rust 候補の比較

| 候補 | 内容 | 判定 |
|---|---|---|
| `tokenizers` 0.23.2 | `Tokenizer::from_file` / `from_bytes` で `tokenizer.json` をそのまま読める。`encode(&str, add_special_tokens)`、`decode(&[u32], skip_special_tokens)`、`token_to_id`、`get_vocab_size`。Apache-2.0。 | **採用** |
| `tokenizers` 1.0.0-rc.6 | 2026-12-10 公開のプレリリース。crates.io の最新安定版は 0.23.2。 | 見送り |
| `hf-hub` 1.0.0 | HF Hub のダウンロードクライアント（Apache-2.0）。`tokenizers` の `http` feature が内部で使う。 | **不要**（エンジンは DL しない） |
| 自前の byte-level BPE | `tokenizer.json` の vocab/merges を読むだけなら小さい。C/C++ ビルド依存を避けられる。 | 代案（下記） |

### 3.1 `tokenizers` クレートの根拠
- バージョンとメンテ: crates.io の 0.23.2（2026-09-03）が最新安定、1.0.0-rc.2〜rc.6 が 2026-09〜12 に続く。GitHub の最終 push は 2026-12-10、累計 55,530,544 DL（https://crates.io/crates/tokenizers 、https://github.com/huggingface/tokenizers/releases ）。ライセンス Apache-2.0。docs.rs のビルドは 0.23.2 成功（`https://docs.rs/crate/tokenizers/0.23.2/status.json` が `doc_status: true`）。
- 既定 feature は `progressbar`, `onig`, `esaxx_fast`（https://docs.rs/crate/tokenizers/0.23.2/source/Cargo.toml の `[features]`、0.23.2 のソースで確認）。推論だけなら `esaxx_fast`（Unigram 学習用 C++）と `progressbar` は不要。ByteLevel の正規表現は `SysRegex`（onig）を使う（https://docs.rs/crate/tokenizers/0.23.2/source/src/pre_tokenizers/byte_level.rs の 44 行目）。fancy-regex は `unstable_wasm` feature 経由のみ。
- **Windows x64 ビルド実測**: この環境（`x86_64-pc-windows-msvc`、cargo 1.100.1）で (a) 既定 feature、(b) `default-features = false, features = ["onig"]` の両方がビルドでき、(b) で `encode`/`decode` が動いた。onig は C コンパイラ（MSVC）が必要。
- 同一出力の実測（`tokenizer.json` を `Tokenizer::from_file`）:
  - `"これは日本語です"` → `[268, 262, 253, 304, 358, 698, 246, 255]`。Swift テスト（`EfficientNGramTests.swift:11`）の期待値と一致。decode も往復一致。
  - Swift 側の高速経路サンプル（`EfficientNGramTests.swift:167-178` の 10 個）で、全文 encode とスカラー毎 encode の連結が一致。
  - `"<s>あ"` → `[2, 277]`（added token は切り出される）。`bos=2 eos=3 unk=0`、`get_vocab_size = 6000`（Swift のハードコード 6000 と一致）。
  - 語彙内の全 ID の `decode([id])` を調べ、2 スカラー以上になるトークンは 8 個。

## 4. 意味上の落とし穴（移植時に必ず対応）

1. **語彙に無いバイト文字の扱いが違う（実測＋ソース読み）。** Rust `tokenizers` の BPE は `unk_token` が無いと語彙外の文字を**黙って捨てる**（https://docs.rs/crate/tokenizers/0.23.2/source/src/models/bpe/model.rs の 465-545 行、517 行の `if let Some(unk_token)` が偽のとき何も追加しない）。実測で `"a b"` → `[68, 69]`、`"x\ny"` → `[91, 92]`（空白・改行が消える）。一方 Swift は設定ファイル側の `unk_token="[UNK]"` を使うため、`BPETokenizer.swift:96-98,179-191` により各語彙外ピースが **`[UNK]`(ID 0) を UTF-8 バイト数だけ**出す。例えば半角スペース 1 個は `Ġ`（UTF-8 で 2 バイト）なので `[0, 0]` になるはず。**これは Swift のソース読みで導いた結果で、Swift 実機では未実行（この環境に Swift が無い）。** エンジンのプロンプトに空白・改行が入るかは未調査。入るなら、ラッパー側でスカラーのバイト列をバイト文字に写し、語彙に無い文字を含むスカラーを Swift と同じ ID 列（`[UNK]` の個数も含む）に置き換える必要がある。Swift 実機でのゴールデン採取が必須。
2. **高速経路（既定）はスカラー毎に BPE する。** エンジンの `Sources/EfficientNGram/Tokenizer.swift:57-72`。全文 BPE と一致するのは、この語彙で merges がスカラー境界を跨がないとき（上のサンプルでは一致）。Rust でも既定をスカラー毎＋キャッシュにすれば、(a) 1 スカラーは必ず正規表現の 1 トークンに収まるため ICU(Swift)と onig(Rust) の Unicode 表の差は影響しない、(b) `"<s>"` という文字列が入力に含まれても added token にならない（Swift 高速経路と同じ）。全文 encode（`encodeSlow` 相当）を移植するなら ICU と onig の `\p{L}` `\p{N}` の差が残る（未確認）。
3. **`decode` 後の `cleanUp`。** Swift は `" ."` などを置換する（上記 2 節）。Rust `tokenizers` の ByteLevel デコーダにはこの処理が無い。ラッパーで同じ置換を同じ順で行う。`decode` の `skip_special_tokens` は Swift 既定が false（`Tokenizer.swift:382`）なので Rust でも `false` を渡す。
4. **不正 UTF-8 のデコード。** 先頭バイトだけのトークンを `decode` すると両者とも U+FFFD になる（Rust 実測 `"�"`）。`tokenToSingleCharacter`（`ZenzCompatibleInputLanguageModelContext.swift:55-60`）は Swift の `Character` 数（書記素クラスタ）が 1 かを見る。Rust では `char` 数ではなく `unicode-segmentation` の書記素数で数えること。U+FFFD の個数が途中切れのシーケンスで Swift と一致するか（Rust は `String::from_utf8_lossy`、docs.rs 0.23.2 の `byte_level.rs` 170 行）は未確認。
5. **BOS/EOS は自動では付かない。** ByteLevel 後処理は何も足さない（Swift `PostProcessor.swift:81-84`、Rust 実測 `[2, 277]` は入力に `<s>` を書いたため）。Trainer/Inference が `startTokenID`/`endTokenID` を明示的に足す設計をそのまま写す。
6. **`vocabSize` は 6000 固定。** `Tokenizer.swift:83-86`（FIXME）。Rust では `get_vocab_size(true)` が 6000 を返すが、確率配列の長さは固定値で持つ方が Swift と同じ。
7. **リソースの置き場所。** `Bundle.module` は無いので `include_bytes!` で `tokenizer.json` を埋め込むのが簡単。`tokenizer_config.json` は Rust 側では使わない（unk/bos/eos の ID は `tokenizer.json` から引ける）が、落とし穴 1 の `[UNK]` 挙動の根拠はこのファイルなので、仕様として残すこと。CC BY-SA 4.0 の表示を同梱物に残す。
8. **ライセンス・配布。** `tokenizers` 0.23.2 は Apache-2.0、`onig` 6.5.3 と `onig_sys` 69.9.3 は MIT（各 Cargo.toml の `license`、https://docs.rs/crate/onig/6.5.3/source/Cargo.toml ）。`onig_sys` が同梱・ビルドする Oniguruma 本体のライセンスは未確認。トークナイザーデータは CC BY-SA 4.0。

## 5. 推奨

`tokenizers = { version = "=0.23.2", default-features = false, features = ["onig"] }` ＋ ラッパー（スカラー毎キャッシュ、語彙外文字の `[UNK]` 再現、`decode` の `cleanUp`、書記素数での 1 文字判定）。C ツールチェーンを避けたい場合の代案は、`tokenizer.json` の vocab/merges を読む自前のバイトレベル BPE（Swift の `bpe` と `hexaEncode` をそのまま写すと落とし穴 1 を含めて再現しやすい）。どちらでも、Swift 実機で空白・改行・astral 文字を含む入力のゴールデン ID 列を採取して比較テストに入れる。

## 6. 未確認点
- Swift 実機での出力（落とし穴 1 の `[0, 0]` など）。この環境に Swift 実行環境が無い。
- エンジンが実際に解決する swift-tokenizers のコミット（`Package.resolved` 不在）。
- 全文 encode での ICU と onig の `\p{L}` `\p{N}` の差。
- 途中切れ UTF-8 の U+FFFD 個数が Swift と Rust で一致するか。
- Windows で Swift 側の `Transformers`（Jinja を含む）が実際にビルドできているか（`Package.swift` は無条件で依存しているが、ビルド結果は未確認）。
