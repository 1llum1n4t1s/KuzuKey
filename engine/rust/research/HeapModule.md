# HeapModule (apple/swift-collections の Heap) の Rust 置き換え調査

対象コミット: AzooKeyKanaKanjiConverter 6da8174。調査日 2026-12-12。
結論を先に書く。**swift-collections の `Heap`（min-max ヒープ）を Rust に忠実に手移植する（Heap の実装は数百行、Apache-2.0）。`std::collections::BinaryHeap` や `min-max-heap` クレートへの単純な置き換えは、同点（tie）のときの順序が変わり得るので推奨しない。** 同点が起きない（浮動小数の完全一致が無い）入力なら、どの実装でも結果は同じになる。

## 1. エンジンが使っている API

### 1.1 依存
- `Package.swift:18` で `apple/swift-collections` (from 1.0.0)、`:178` で `KanaKanjiConverterModule` に製品 `Collections` を足す。テストターゲットにも `:102`。`import HeapModule` は `FixedSizeHeap.swift:2` の 1 か所だけ。
- `Heap` が入ったのは swift-collections 1.1.0（2024-02-08 公開。1.0.0 のツリーに HeapModule は無い。GitHub API で確認）。下記の版差は 1.1.4 と 1.2.0 のソースで確認。`Package.resolved` はエンジンに無いので、実際に解決される版は不明（新規解決なら最新 1.x ＝ 1.7.7、2026-11-30）。
- **Windows で使われるか**: `FixedSizeHeap` は `Zenzai/Zenz/` 配下で、`Package.swift:161-168` により Windows でも `Zenzai`/`ZenzaiCPU` トレイト有効時は llama.cpp 経由の Zenzai 経路が有効になるため、使われる（SwiftyMarisa のような Windows 除外条件は Heap には無い）。HeapModule 自体が Windows でビルドできるかは未確認。

### 1.2 ラッパー `FixedSizeHeap`（`Sources/KanaKanjiConverterModule/ConversionAlgorithms/Zenzai/Zenz/FixedSizeHeap.swift`）
サイズ上限付きの「上位 N 件」ヒープ。
| 行 | 操作 | 内部で呼ぶ `Heap` API |
|---|---|---|
| 9-11 | `init(size:)` | `Heap<Element>` を `[]` で作る |
| 13-15 | `removeMax()` | `heap.removeMax()` |
| 17-19 | `removeMin()` | `heap.removeMin()` |
| 22-32 | `insertIfPossible(_:)` | 件数 < size なら `insert`。そうでなければ `element > heap.min` のときだけ `replaceMin(with:)`（**厳密な `>`**。同点は入れ替えない） |
| 34-36 | `unordered` | `heap.unordered`（内部配列の順） |
| 38-44 | `max` / `min` | `heap.max` / `heap.min` |
| 46-48 | `isEmpty` | `heap.isEmpty` |

### 1.3 利用箇所と比較関数
全て `Comparable` を**1 つの Float のみ**で定義している（同値＝同点が普通に起き得る型）。
| 利用 | 要素と比較キー | 使い方 |
|---|---|---|
| `ZenzCandidateEvaluator.swift:264-270,282` | `TokenAndLogit`（`logit` のみで `<`）、サイズ 3（`requestRichCandidates` でなければ 0） | 全語彙(`n_vocab`)の logit を `insertIfPossible`（`:303,334`）→ `tokenHeap.max` で最大要素を取り（`:310,341`）、`maxItem.token` を以後の判定に使う。ID 一致時は `tokenHeap.removeMax()`（`:394`）してから `unordered` を列挙（`:399`） |
| `ZenzCandidateEvaluator.swift:255-257,272` | `AlternativeHighProbToken`（`probabilityRatioToMaxProb` のみで `<`）、サイズ 5（同様に 0） | `tokenHeap.unordered` の**配列順**に `insertIfPossible`（`:399-408`） |
| `ZenzaiTypoCandidateGenerator.swift:431-438,512-519` | `TokenLogProb`（`logProb` のみ）、サイズ `max(1, k*4)` | 全語彙を挿入し、`heap.unordered.sorted(by: >)`（`:519`）の順で先頭から文字化・重複除去・`k` 件採用 |
| `ZenzaiTypoCandidateGenerator.swift:399-415,1170-1230` | `ScoredHypothesis`（`==`/`<` ともに `score` のみ）、サイズ `max(1, beamSize)` | ビーム探索。`heap.min?.score`（`:1204`）で枝刈り、最後に `heap.unordered.sorted(by: { $0.score > $1.score })`（`:1230`） |

なお `ZenzCandidateEvaluator.swift:347-358` の非リッチ経路は、同点なら**先に出た ID を残す**（`>` のみで更新）単純な最大探索。リッチ経路は Heap の同点規則が効くため、同じ入力でも経路で最大トークンが違い得る。

## 2. Swift `Heap` の性質（swift-collections 1.7.7 のソースを読んだ内容）
出典: https://github.com/apple/swift-collections/blob/1.7.7/Sources/HeapModule/Heap.swift 、同 `Heap+UnsafeHandle.swift`。
- min-max ヒープ（Atkinson ら 1986）。完全二分木を幅優先で 1 本の配列に格納、偶数レベルが min レベル・奇数レベルが max レベル（`Heap.swift:26-42`）。
- `unordered` は内部配列のコピー（`Heap.swift:101-103`）。ドキュメントで「順序は未規定で、版により変わり得る」と明記（`:44-49`）。
- `min` は先頭要素（`:158-160`）。`max` は要素 3 個以上なら `Swift.max(buffer[1], buffer[2])`（`:166-178`）。`Swift.max` は同値のとき**後ろの引数 y を返す**（`y >= x ? y : x`、https://github.com/swiftlang/swift/blob/main/stdlib/public/core/Algorithm.swift#L54-L57 ）。
- `insert`: 末尾追加 → `bubbleUp`（`Heap.swift:145-152`、`Heap+UnsafeHandle.swift:105-130`）。`replaceMin(with:)`: 根と交換 → `trickleDownMin`（`Heap.swift:261-272`）。`popMax`: 末尾を取り出し、最大ノードと交換 → `trickleDownMax`（`:206-225`）。
- 同点時の選択規則: `minValue(a,b)` は同値なら **a**（`self[b] < self[a] ? b : a`）、`maxValue(a,b)` は同値なら **b**（`self[b] >= self[a] ? b : a`）（`Heap+UnsafeHandle.swift:88-100`）。`trickleDownMin` は孫 4 つを対で比較して最小を選び（`:155-180`）、孫が揃わないときは `_minDescendant`（`:218-248`）で子と孫を比較する。
- **同点規則は swift-collections の版で違う。** 1.1.4 は `minValue = self[a] < self[b] ? a : b`（同値なら b）・`maxValue = self[a] < self[b] ? b : a`（同値なら a）。1.2.0 以降（確認は 1.2.0 / 1.2.1 / 1.3.0 / 1.4.0 / 1.7.7）は `minValue` が同値なら a、`maxValue` が同値なら b。変更コミット: https://github.com/apple/swift-collections/commit/5edd1be23ce06d55da78f2aa3a56efe7eeaba071 「Make Heap._UnsafeHandle min/maxValue tie-breaker consistent with Swift.min/max」ほか d93a6ab8a1（2025-05-16）。**エンジンの出力（同点時）は swift-collections の解決版に依存する。**
- Swift の `sorted(by:)` は安定ソートが保証されている（https://github.com/swiftlang/swift/blob/main/stdlib/public/core/Sort.swift#L40-L41 ）。Rust の `slice::sort_by` も安定。ただし入力の並び（`unordered` の配列順）が同点の出力順を決める。

## 3. Rust 候補の比較

| 候補 | 内容 | 同点・順序の再現 | 判定 |
|---|---|---|---|
| 手移植（swift-collections の Heap を Rust へ） | `Heap.swift` ＋ `Heap+UnsafeHandle.swift` ＋ `_HeapNode.swift` の約 960 行（コメント含む）。Apache-2.0 with Runtime Library Exception（`Heap.swift` ヘッダーと `LICENSE.txt`、https://github.com/apple/swift-collections/blob/1.7.7/LICENSE.txt ）。Rust ソースへ移植する場合は版権表示と出典を残す | `unordered` の配列順まで一致させられる。**版は解決版に合わせる**（1.1.x か 1.2.0 以降か） | **採用** |
| `min-max-heap` 1.3.0（tov/min-max-heap-rs） | 同じ min-max ヒープ。`push` `peek_min` `peek_max` `pop_min` `pop_max` `replace_min` `into_vec` など。MIT/Apache-2.0。最終更新 2019-12-30、DL 約 1,096 万、リポジトリ最終 push 2025-01-28 | アルゴリズムが別。子と孫を一列に走査し、厳密な比較で最初の最良を採る（`src/hole.rs:65-102`）。Swift は孫を対で比較（`Heap+UnsafeHandle.swift:155-180`）。**同点で `into_vec`/`iter` の順と最大要素が一致する保証なし**（実機未比較） | 同点を無視してよいと決めた場合のみ |
| `std::collections::BinaryHeap` | 最大ヒープのみ。`Reverse` で最小ヒープにもできるが、両端（`min` と `max`）は同時に持てない | `removeMax`/`max`/`replaceMin` を同時に必要とする `ZenzCandidateEvaluator`（`:310,394`）を表現できない。同点規則も別 | 不採用 |
| `binary-heap-plus` 0.5.0 | `BinaryHeap` の拡張（比較関数付き）。DL 約 993 万、2022-09-30 最終 | 同上（片端のみ） | 不採用 |

出典: https://crates.io/crates/min-max-heap 、https://github.com/tov/min-max-heap-rs 、https://crates.io/crates/binary-heap-plus 、https://doc.rust-lang.org/std/collections/struct.BinaryHeap.html 。

## 4. 意味上の落とし穴
1. **同点で出力が変わる。** 比較キーが Float 1 つなので、logit/logProb/score が同値の要素が複数あると、どれが `max`・`unordered` 先頭・`replaceMin` で残るかが実装依存。`FixedSizeHeap.insertIfPossible` の厳密な `>` と、ヒープ内部の同点規則の両方を再現する必要がある。通常の学習済みモデルの logit では同値は稀と推測するが、量子化モデルなどでは起き得る（頻度は未計測）。
2. **Float の比較。** Rust の `f32` は `Ord` を持たない。ラッパー型の `Ord` を `partial_cmp`/`<`（Swift の `<` と同じ意味）で書く。`f32::total_cmp` を使うと `-0.0 < 0.0` となり、Swift の `-0.0 == 0.0` と同点判定が変わる。NaN は Swift では `<` が常に偽（同値でも大小でもない）なので、`unwrap()` の `partial_cmp` は NaN で panic する点に注意（NaN が来ないことの確認か、Swift と同じ `<` ベースの比較関数を直接使う）。
3. **`Comparable` の他演算子の既定実装。** Swift の `>`, `>=`, `<=` は `<` から導出される。手移植では `a > b` ＝ `b < a`、`a >= b` ＝ `!(a < b)` と同じ導出にする（`maxValue` の `>=` は `!(self[b] < self[a])` で、NaN を含むと `<=`/`>=` の素朴な書き方と結果が変わる）。
4. **`unordered` に依存するコード。** `ZenzCandidateEvaluator.swift:399-408`（altTokens への挿入順）、`ZenzaiTypoCandidateGenerator.swift:519,1230`（その後の安定ソート）は、`unordered` の並びがそのまま結果に出る。Rust の `Vec` を Swift の `ContiguousArray` と同じ並びに保つこと。
5. **swift-collections の版。** 1.1.x と 1.2.0 以降で同点規則が反転している。エンジンを build する消費側（azooKey 本体など）の `Package.resolved` を確認し、その版に合わせる。確認できない場合は最新（1.7.7）を基準にし、その旨を明記する。
6. **空ヒープ。** `removeMin`/`removeMax` は空だと `popMin()!` で trap（`Heap.swift:234-247`）。`FixedSizeHeap(size: 0)` は `insertIfPossible` が常に false で空のまま。`removeMax()` は `ZenzCandidateEvaluator.swift:394` で `requestRichCandidates` が真のときだけ呼ばれ、そのときサイズは 3。
7. **`Heap` は `Sequence` でない。** 列挙は `unordered` のコピー（`Array(_storage)`）。Rust ではスライス参照で足りるが、列挙中に変更しない。

## 5. 推奨と検証方法
`HeapModule` 相当を自前クレートの 1 モジュール（`Heap<T: Ord>` ではなく、Swift の `<` を表す比較トレイトを持つジェネリック）として手移植し、`FixedSizeHeap` はその薄いラッパーにする。移植後の検証:
- Swift の `Heap` に同じ操作列（`insert`/`replaceMin`/`popMax`、同点を多数含む）を与えたときの `unordered` と `max`/`min` を Swift 実機で記録し、Rust の出力と全一致を確認する（記録は本調査では未実施。この環境に Swift が無い）。
- 乱数（同点を高頻度で含む離散値）での差分テスト。
- 手移植しない妥協案を取る場合は、`min-max-heap` を使い「同点でも結果が変わらない」ことを保証できるよう、比較キーに ID などの全順序を足す（Swift との出力差が出ることを承知の上で）。

## 6. 未確認点
- 実際に解決される swift-collections の版（1.1.x か 1.2.0 以降か）。
- Swift 実機での `Heap` の同点時出力（手移植の正解データ）。
- HeapModule が Windows の Swift ツールチェーンでビルドされているか。
- `min-max-heap` と Swift `Heap` の同点時の出力差が実際に出る入力の具体例（アルゴリズムの差からの推定で、実行していない）。
- 実運用の logit で同値が起きる頻度（モデルとデータに依存し、未計測）。
