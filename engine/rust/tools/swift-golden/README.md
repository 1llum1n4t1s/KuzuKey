# swift-golden

Swift 6.4.3（Windows）で元の AzooKeyKanaKanjiConverter のソースを動かし、Rust 移植の照合に使う「golden」と
Unicode の実測表を作る小さな Swift パッケージ。`engine/Sources` と `engine/Package.swift` は読むだけで変更しない。

## 構成

- `Package.swift`: ターゲットは `SwiftUtils`・`EfficientNGram`（どちらも `engine/Sources` のコピー）と、実行ファイル `GoldenGen`。コピーが無いとき（Dependabot が依存を調べるとき）は `GoldenGen` だけを宣言する。
- `copy-sources.ps1`: `engine/Sources` の `SwiftUtils` 一式と `EfficientNGram` の `Tokenizer.swift`・`tokenizer/` を `Sources/` へコピーする。
  コピーは `.gitignore` 済み（元のソースが正本）。
- `run.ps1 <モード> <出力ファイル> [入力ファイル]`: VS の開発環境（`SDKROOT`・ユーザーの `PATH` 込み）を整えて
  `swift run --manifest-cache none -c release -Xswiftc -enable-testing GoldenGen ...` を実行する。`build` だけ渡すとビルドのみ。
  `-enable-testing` は `@testable import SwiftUtils`（`CharacterUtils.isKogana` などが internal）に要る。
- `Sources/GoldenGen/main.swift`: 各モードの本体。
- `gen-rust-tables.ts`: `unicode` モードの出力から Rust のソース（`swift_unicode_tables.rs`）を作る Bun スクリプト。

## 手順

```powershell
cd D:\Dev\Kuzukey\engine\rust\tools\swift-golden
pwsh -NoProfile -File copy-sources.ps1      # 初回と、engine/Sources が変わったとき
$R = 'D:\Dev\Kuzukey\engine\rust\crates'
```

| モード | 実行 | 出力先（Rust 側の golden） | 使うテスト |
|---|---|---|---|
| `strings` | `run.ps1 strings <出力> $R\swift-utils\tests\golden\swift_utils.json` | `swift-utils\tests\golden\swift_utils.json` | `swift_golden.rs`（文字列・Character・数値の description） |
| `tokenizer` | `run.ps1 tokenizer <出力>` | `efficient-ngram\tests\golden\tokenizer.json` | `efficient-ngram\tests\swift_golden.rs` |
| `slow-extra` | `run.ps1 slow-extra <出力>` | `efficient-ngram\tests\golden\slow_extra.json` | 同上（全文 encode。added token の区切り位置のずれを含む） |
| `unicode` | `run.ps1 unicode <出力>` | `swift-utils\tests\golden\unicode.json` | `swift-utils\tests\swift_unicode.rs` |
| `segmentation` | `run.ps1 segmentation <出力>` | `swift-utils\tests\golden\segmentation.json` | 同上（書記素分割・NFC・NFD の代表列） |
| `replace` | `run.ps1 replace <出力>` | `swift-utils\tests\golden\replace.json` | `swift_golden.rs` の `replacing_occurrences_matches_swift` |
| `dictionary` | `run.ps1 dictionary <出力> <Dictionary フォルダー>` | `kana-kanji-converter\tests\golden\dictionary.json` | `kana-kanji-converter\tests\data_structure_golden.rs`（DictionaryBuilder の出力のバイト同一・実辞書 221 識別子の LOUDS の引き結果・`String.contains("\t")`。`copy-sources.ps1` が Entry と DataStructure を `Sources/DictionaryData/` へコピーする） |
| `heap` | `run.ps1 heap <出力>` | `kana-kanji-converter\tests\golden\heap.json` | `kana-kanji-converter\tests\zenzai_fixed_size_heap_tests.rs`（swift-collections 1.7.8 の `Heap` の同点時の挙動。Collections を依存に足した） |

`strings` は入力の文字列の一覧を、既存の `swift_utils.json` から読み、戻り値だけを Swift で計算し直す
（入力のコーパスを作った最初のコードは残っていない。入力はこの JSON が正本）。同じ入力から、複数スカラーの
`Character`（`"ª\u{301}"` など）の行も作る。

`unicode` の出力を取り込むと、Unicode の版が Swift と違っても Rust が Swift と同じ結果になる:

```powershell
bun --no-env-file gen-rust-tables.ts $R\swift-utils\tests\golden\unicode.json $R\swift-utils\src\swift_unicode_tables.rs
cd D:\Dev\Kuzukey\engine\rust; cargo fmt; cargo test --workspace
```

`swift_unicode_tables.rs` の内容: `Character.isLowercase`・`isUppercase`（1 スカラー）、`lowercased()`・`uppercased()` のスカラー単位の変換、
ICU の `\p{L}`・`\p{N}`・`\p{Z}`・`\s`、`replacingOccurrences` の一致を止める直後のスカラー。

## 注意

- 全スカラー（0..=0x10FFFF）を走査するので `unicode` は数分かかる。
- 正規化（NFC・NFD）は標準ライブラリの内部実装（`@_spi(_Unicode)` の `_nfd`・`_nfc`。`String` の `==` と同じもの）で測る。
  Foundation の `precomposedStringWithCanonicalMapping` とは一部のスカラーで結果が違うので使わない。
- `.build\release` のシンボリックリンクを作れない警告（I/O error 512）は無害。
