# SwiftyMarisa の Rust 置き換え調査

対象コミット: AzooKeyKanaKanjiConverter 6da8174。調査日 2026-12-12。
結論を先に書く。**純 Rust 実装の `rsmarisa` 0.4.2 を使い、既存の `.marisa` ファイルは「読み取り」中心で扱う。** ただし (1) C++ 製ファイルとの互換性は Swift 製の実ファイルで未検証、(2) 0.4.2 は debug ビルドで特定の検索が panic する（回避策あり）、(3) 成熟度が低い、の 3 点を移植の最初に確かめる。

## 1. エンジンが使っている API

### 1.1 依存と Windows での扱い
- 依存宣言: `Package.swift:29` で `ensan-hcl/SwiftyMarisa` (from 0.0.1)、`:30` で `EfficientNGram` に `SwiftyMarisa` 製品を足す（`Zenzai`/`ZenzaiCPU` トレイト時のみ）。
- **Windows・Android では除外**: `Package.swift:27-31` の `#if (!os(Linux) || !canImport(Android)) && !os(Windows)` の中にある（コメント `:28`「Android環境・Windows環境ではSwiftyMarisaが利用できないため」）。この `#if` は Package.swift を評価するホストの OS で決まる点に注意。
- Windows でのコード側: `Inference.swift:2` の `#if canImport(SwiftyMarisa) && Zenzai` が偽になり、`:243-263` のモックが使われる（`bulkPredict` が一様分布 `1/6000` を返し、`generateText` は `"[Error] Unsupported"`）。**つまり Swift 版は Windows では N-gram LM が実質動かない。** Rust 版で Marisa を Windows でも動かすと Swift 版にない機能になる（Windows でどう振る舞わせるかは親の方針判断）。
- SwiftyMarisa 自体: ensan-hcl/SwiftyMarisa は vovasty/SwiftyMarisa のフォーク、v0.0.1（91acc3c）のみ、最終 push 2026-09-05、ライセンスは BSD-2-Clause と LGPL のデュアル（`LICENSE.md` 冒頭）。同梱 C++ は `Sources/marisa-trie/`。SwiftPM は Cxx 相互運用（`Package.swift` の `.interoperabilityMode(.Cxx)`）。出典 https://github.com/ensan-hcl/SwiftyMarisa/tree/91acc3cb0e747e0bd4b0e0813d42fb273d10e62f

### 1.2 使っている Swift 側 API（`Sources/SwiftyMarisa/SwiftyMarisa.swift`、上記コミット）
| API | 使用箇所（エンジン） | 備考 |
|---|---|---|
| `Marisa()` | `Inference.swift:36-39`、`Trainer.swift:297,314,366,384` | |
| `load(_ path: String)` | `Inference.swift:41-44`、`Trainer.swift:298,315` | C++ `Trie::load`。例外処理なし（`cmarisawrapper.h:114`） |
| `search(_ query: [Int8], .predictive) -> AnySequence<[Int8]>` | `Inference.swift:50,62`、`Trainer.swift:302,318` | **予測検索のみ。** `.prefix`・`lookup`・`String` 版・逆引きは未使用 |
| `build { builder in builder([Int8]) }` | `Trainer.swift:367-377,385-395` | 学習 CLI 側のみ |
| `save(_ path: String)` | `Trainer.swift:378,396` | 学習 CLI 側のみ |

推論（変換器本体）が使うのは **`load` と `search(.predictive)`** だけ。`build`/`save` は学習 CLI（`Trainer.swift`）専用。

### 1.3 トライの中身（データ形式）
- ファイル名: `<base>_c_abc.marisa` `_c_bc.marisa` `_u_abx.marisa` `_u_xbc.marisa` `_r_xbx.marisa`（`Trainer.swift:167-171,437-441`）。推論が読むのは c_abc/u_abx/u_xbc/r_xbx の 4 つ（`Inference.swift:41-44`）。
- キー符号化（`Trainer.swift:227-248,262-276`）: 1 トークン = 2 バイト `(token/126+1, token%126+1)`（`div = Int8.max - 1 = 126`）。区切り `keyValueDelimiter = Int8.min`（バイト 0x80、`:145`）、`predictiveDelimiter = Int8.min + 1`（0x81、`:146`）。値は 5 バイトの 126 進数各桁 +1（`:237-243`、復号は `Inference.swift:6-15`）。バイト 0 は現れない（+1 しているため）。
- 検索の使い方:
  - `getValue`（`Inference.swift:48-57`）: クエリ = `encodeKey(key) + [0x80]` の予測検索。キー＋0x80 以降は固定長 5 バイトの値なので一意に決まる。
  - `bulkGetValueWithSum`（`Inference.swift:60-81`）: クエリ = `encodeKey(prefix) + [0x81]`。結果から先頭 2 バイト（トークン）・0x80・5 バイト値を取り出して `vocabSize` 長配列に詰める。0x81 は c_abc と u_xbc の「最後のトークンの直前」に入る（`Trainer.swift:256-260,445-454`）。
  - 全件列挙（`Trainer.swift:296-325`）: 空クエリの予測検索がうまくいかないため、先頭バイト `0..<127` を 1 バイトずつクエリにして列挙している（コメント `:299`）。
- **結果の順序には依存しない**（辞書・配列・集合に詰めるだけ）。上記のキー設計は一意性があるため、最初の 1 件を採る `getValue` も順序の影響を受けない。

### 1.4 C++ ラッパーの癖（`Sources/marisa-trie/include/cmarisawrapper.h`）
- `marisa_add_word(const char*)`（`:60-62`）は `Keyset::push_back(const char*)` で **NUL 終端文字列扱い**。`marisa_search` は `strlen(query)` でコピー（`:79`）。Swift の `[Int8]` は NUL 終端が保証されないため、構築・検索とも未定義動作の余地がある（エンジンのキーに 0 バイトは無いので意図的な NUL 終端は不要だが、終端バイトの有無は実装依存）。**Swift 製 `.marisa` ファイルの内容が理想形になっているかは未確認。**
- `SwiftyMarisa.swift:133,160` の `guard len > 0` で、長さ 0 のキーが来ると列挙が止まる（エンジンのキーは空にならない）。

## 2. Rust 候補の比較

| 候補 | 方式 | ライセンス | メンテ | Windows x64 | 判定 |
|---|---|---|---|---|---|
| `rsmarisa` 0.4.2 | 純 Rust 移植 | BSD-2-Clause | 2026-01-26 初公開〜2026-06-01 に 7 リリース。★9、貢献者 3 人、DL 約 8.6 千。GitHub 上のライセンス表示は NOASSERTION（`LICENSE` と Cargo.toml は BSD-2-Clause、原作者の表記あり） | 実測でビルド・実行できた（C コンパイラ不要） | **採用** |
| `marisa-ffi` 0.3.1 | C++ libmarisa の FFI。cmake と C++20 コンパイラが必要 | BSD-2-Clause | 2025-10-13 最終、DL 678、★1。docs.rs ビルド成功 | 未検証（README は Windows 対応と記載） | 次点 |
| `marisa-rs` 0.1.2 | C++ ラッパー | LGPL-2.1-or-later | 2025-07-23 最終、リポジトリは GitHub 外。docs.rs ビルド失敗（`doc_status:false`） | 未検証 | 不採用（LGPL とビルド失敗） |

出典: https://crates.io/crates/rsmarisa 、https://github.com/tokuhirom/rsmarisa 、https://crates.io/crates/marisa-ffi 、https://github.com/shinecrazy/marisa-ffi 、https://crates.io/crates/marisa-rs 、https://docs.rs/rsmarisa 。

### 2.1 API の対応（`rsmarisa` 0.4.2、ソース `src/keyset.rs` `src/agent.rs` `src/trie.rs`）
| Swift | rsmarisa |
|---|---|
| `Marisa()` + `load(path)` | `Trie::new()` + `trie.load(path)`（`Result`）。`trie.mmap(path)` と `trie.map(&'static [u8])`（`include_bytes!` 用）もある |
| `search(bytes, .predictive)` | `Agent::new(); agent.init_state()?; agent.set_query_bytes(bytes); while trie.predictive_search(&mut agent) { agent.key().as_bytes() }` |
| `build { builder(bytes) }` | `Keyset::push_back_bytes(bytes, weight)` → `trie.build(&mut keyset, 0)` |
| `save(path)` | `trie.save(path)` |

バイト列 API なので Swift の NUL 終端問題は無い。`[u8]` と `[i8]` の変換だけ注意（0x80/0x81 は `u8` で扱う）。

### 2.2 実測した挙動（rsmarisa 0.4.2、Windows x64 MSVC、`trie.build` → `save` → `load` の往復）
- エンジン形式のキー（0x80/0x81 区切り、5 バイト値）で、クエリ `[2,10,3]` `[2,10,0x81]` `[1]` は期待どおりの集合を返す。空クエリは全 5 キーを返す（Swift ラッパーでは空クエリがうまくいかず回避していたが、Rust 側では全件列挙が 1 回で済む）。
- 0 バイトを含むキーも保持できる（`[1,0,2]` 等）。
- **debug ビルドで panic**: キー＋0x80 を丸ごとクエリにした予測検索（`getValue` と同じ形、`[2,10,3,20,0x80]`）が `rsmarisa-0.4.2/src/grimoire/trie/tail.rs:430`（`let start_offset = offset - query_pos;`）で `attempt to subtract with overflow` となった。release ビルドでは正しい結果を返した（C++ の `size_t` ラップアラウンド前提のコードが debug のオーバーフロー検査に当たる）。`Cargo.toml` に `[profile.dev.package.rsmarisa] overflow-checks = false` を足すと debug でも通った。**`cargo test`（debug）で必ず踏むので、この設定を最初から入れるか、上流へ報告・修正する。**
- 検索結果の順序は C++ と一致するかを**確認していない**（エンジンは順序に依存しないので影響は小さい）。

### 2.3 バイナリ互換性
- 主張: README は「C++ のファイルを読める／書ける、バイト単位で同一」（https://github.com/tokuhirom/rsmarisa/blob/main/README.md の Compatibility 表）。ファイル先頭ヘッダ `We love Marisa.` を検証する。
- **私が確かめた範囲では、C++ で作ったファイルを rsmarisa で読む検証は未実施。** この環境では C++ ビルドを走らせられなかった。エンジンの `.marisa` は Swift 同梱の C++（`Sources/marisa-trie`、upstream marisa-trie のバージョンは未確認）で作られており、バージョン差でファイル形式が変わらないかも未確認。
- 検証手順の案: 実際の Zenzai 用 N-gram `.marisa` 4 ファイルを `rsmarisa` で `load` し、(a) `num_keys`、(b) 全キー列挙数、(c) `decodeEncodedEntry`（`Trainer.swift:328-362`）相当の復号が全件成功すること、(d) Swift の `getValue`/`bulkGetValueWithSum` と同じ入力で同じ値になること、を比較する。`generateText`（`Inference.swift:197-241`）の出力比較も有効。

## 3. 意味上の落とし穴
0. **値の復号の厳しさが 2 系統ある。** 推論側（`Inference.swift:6-15`、`:52,74`）は値の先頭 5 バイトだけ読み（`prefix(5)`）、後ろに余分なバイトがあっても読める。学習側のロード（`Trainer.swift:354`）は `valueEncoded.count == 5` を厳密に要求し、満たさないエントリは捨てる。1.4 の NUL 終端問題が既存ファイルで実際に起きていると末尾にバイトが余り得る。推論側の移植は `prefix(5)` の寛容さを再現すること。互換検証で「厳密な復号が全件成功するか」を見ると、この問題の検出器にもなる。
1. **キーはバイト列であり UTF-8 文字列ではない。** 0x80/0x81 を含む。Rust では `&[u8]` で扱い、`Int8`→`u8` の再解釈（-128→0x80、-127→0x81）を間違えない。
2. **空キーでの予測検索。** Swift は回避していたが、Rust では全件列挙に使える（rsmarisa 実測 5/5）。ただし Swift の回避は「先頭バイト 0..127 を 1 つずつ」だったので、先頭バイトが 127 以上のキーは Swift では列挙されない。エンジンのキーの先頭バイトは `token/126 + 1` で小さい（語彙 6000 なら最大 48）ため差は出ない。
3. **debug パニック**（上記）。
4. **成熟度。** 公開から約 11 か月、貢献者 3 人、DL 少。バイナリ互換を主張するがテストは自前（321 テスト）。実ファイルでの検証を CI に入れること。
5. **学習側を移植するか。** `build`/`save` を使うのは学習 CLI だけ。推論だけ移植するなら `load` と予測検索だけで足りる。学習側を移植する場合は、`rsmarisa` で作ったファイルを Swift 版（C++）が読めるか（逆方向互換）を実ファイルで検証する。
6. **Windows での Swift 版との差。** Swift 版 Windows は N-gram がモック（一様分布）。Rust 版でも同じにするのか、実装するのかは方針判断。

## 4. 推奨
`rsmarisa = "0.4.2"`（`default-features` は mmap 付きで可。大きい辞書なら `mmap`、小さければ `load`）。`[profile.dev.package.rsmarisa] overflow-checks = false` を入れる。実 `.marisa` での互換テストを最初のタスクにし、失敗した場合は `marisa-ffi`（C++ を静的リンク。cmake が必要）へ切り替える。

## 5. 未確認点
（6 章で確認した項目は注記。実ファイルの検証は残る）
- Swift 製の実 `.marisa` ファイルを `rsmarisa` で読めるか（互換性の主張は README のみ、実測は自作の小さいトライだけ）。→ 6章で C++ 製の合成ファイルは確認済み。実ファイルは未確認。
- 同梱 C++ marisa-trie のバージョンと、`rsmarisa` が想定するバージョンの形式差。→ 6章で形式は互換（版は特定できず）。
- Swift ラッパーの NUL 終端未保証による、既存ファイル内のキーの欠損・余剰の有無。→ 6章で NUL 終端ありの理想形は確認済み。実ファイルは未確認。
- 検索結果の順序が C++ と一致するか（エンジンは非依存）。→ 6章で一致を確認済み。
- `marisa-ffi` の Windows ビルド（未実行）。
- `rsmarisa` の大規模辞書での性能・メモリ（未計測）。

## 6. 互換実験の結果（2026-12-12）
本人が ADR-015 で承認した実験。**結論: C++（SwiftyMarisa 同梱）と `rsmarisa` 0.4.2 は、エンジン形式のキー集合で両方向とも読み合え、作ったファイルもバイト単位で同一だった。**

### 6.1 手順と版
- C++: ensan-hcl/SwiftyMarisa を `91acc3cb0e747e0bd4b0e0813d42fb273d10e62f`（2025-04-26）で clone し、同梱の `Sources/marisa-trie/` を MSVC（VS Build Tools 2026、amd64、`/O2 /std:c++17 /DNDEBUG`）で全 `.cc` ごとビルドして小さなハーネスを作った。upstream marisa-trie の版は、ソース・ヘッダー・README のどこにも記載がなく**特定できなかった**（ファイルヘッダーは `We love Marisa.`）。
- Rust: `rsmarisa = "=0.4.2"`、`[profile.dev.package.rsmarisa] overflow-checks = false`、release ビルド。C++ ハーネスは `Keyset::push_back`/`Trie::build`/`save`/`load`/`predictive_search`、Rust 側は `push_back_bytes`/`build`/`save`/`load`/`predictive_search`。
- キー: 固定シード（xorshift64*）で生成。1 トークン = 2 バイト `(t/126+1, t%126+1)`、語彙 6000、境界トークン 0・1・124・125・126・127・251・252・5998・5999 を約 10% 混ぜた。n-gram（1〜5 トークン）3 万件と長いキー（30〜60 トークン）40 件、1 トークンのキーも含む。各 n-gram から (a) `enc(tokens)+0x80+値5バイト`、(b) `enc(前置)+0x81+enc(最後)+0x80+値5バイト` の 2 キーを作り、重複を除いて **60,100 キー**。値は 126 進 5 桁 +1。
- クエリ: **20,674 件**。`getValue` 形（`enc(key)+0x80`）、`bulkGetValueWithSum` 形（`enc(prefix)+0x81`）、0x81 なしの接頭辞、先頭 1 バイト、存在しないキー、空クエリ、`[0x80]`、`[0x81]` など。全クエリの結果（合計 56,968,532 行）をクエリ順・結果順のまま 16 進で出力して比較した。

### 6.2 結果
| 確認 | 結果 |
|---|---|
| num_keys | 5 通りの組み合わせすべてで 60,100 |
| C++ 製ファイルを rsmarisa で load し、全クエリ結果（順序込み）を C++ 自身と比較 | **完全一致**（出力ファイルの SHA-256 が同一） |
| rsmarisa 製ファイルを C++ で load し、同様に比較 | **完全一致** |
| 全キー列挙（空クエリ） | 両実装とも 60,100 件、順序も同一 |
| 結果の順序 | **C++ と Rust で同一**（出力に順序を含めて一致） |
| ファイルのバイト比較 | C++ 製と rsmarisa 製は **同一**（877,872 バイト、全体の SHA-256 先頭 `09E52E93EDBA1B13`）。README の主張どおり |
| 挿入順の影響 | キーをシャッフルして挿入しても、C++・Rust とも同じバイト列（ビルドは挿入順に依存しない） |
| ラッパー相当の呼び方 `push_back(const char*)`（`strlen` 扱い） | エンジンのキーにバイト 0 は無いので、`push_back(ptr,len)` と**バイト同一**。キーの欠け・余りは出なかった |

debug ビルドの panic（2.2）は `overflow-checks = false` を入れたため今回の実験では再現しない（release で実行）。

### 6.3 残る未確認点
- Swift 製の**実際の** `.marisa`（Zenzai の N-gram 4 ファイル）は未検証。Swift の `[Int8]` は NUL 終端が保証されないため、`push_back(const char*)` に渡る実バイト列（終端の後ろの不定値を含みうる）は再現できず、上の「NUL 終端あり」は理想形での確認にとどまる。実ファイルでの `num_keys`・厳密復号（3 章の 0）・`generateText` 出力比較は引き続き必要。
- 同梱 C++ の upstream marisa-trie の版は特定できていない（形式は上の実験で互換だった）。
- 実験の規模は 6 万キー・約 88 万バイト。数百万キー級での挙動と性能は未計測。
- `marisa-ffi` の Windows ビルド、debug ビルドでの panic の上流報告は未実施。
