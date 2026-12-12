# swift-golden/converter

ConversionAlgorithms（Kana2Kanji・Core の各 Processing・Prediction）の golden を、`engine/` の本物のソース（Zenzai トレイトなし）で作る。
親の `swift-golden` とは別パッケージ（`engine` を path 依存にする。親のターゲット名・依存は変えない）。

```powershell
cd D:\Dev\Kuzukey\engine\rust\tools\swift-golden\converter
$G = 'D:\Dev\Kuzukey\engine\rust\crates\kana-kanji-converter\tests\golden'
$D = 'D:\Dev\Kuzukey\engine\Sources\KanaKanjiConverterModuleWithDefaultDictionary\azooKey_dictionary_storage\Dictionary'
pwsh -NoProfile -File run.ps1 build                                   # ビルドだけ
pwsh -NoProfile -File run.ps1 $G\conversion_algorithms.json $G\conversion_inputs.json $D   # 約 2 分
```

- 入力は `tests/golden/conversion_inputs.json`（`[{id, text, style}]`。style は `direct` か `roman`）。Rust の `tests/conversion_algorithms_golden.rs` も同じ一覧を読む。
- 入力ごとに、全文変換（誤り補正の有無）、1 文字ずつの入力（`changed`）、`no_change`、接頭辞制約（N_best 10・1、`hasEOS`）、増分キャッシュ付きの辞書引き、
  変換中の予測変換、確定後の予測変換・ゼロヒント予測、文節確定後（`afterComplete`）の結果を書く。
- 一覧は全件だと 1 GB 近くになるので、件数・値の列のハッシュ・値の降順の先頭 20 件だけ残す（`ListJ`）。ラティスのノードは件数とハッシュだけ。
- `Kana2Kanji` は internal なので `@testable import` を使う。`run.ps1` が `-Xswiftc -enable-testing` を付ける。

## ApiGolden（ConverterAPI の照合）

`Package.swift` の別ターゲット `ApiGolden`（既存の `ConverterGolden` は変えない）。`run.ps1 -Target ApiGolden -ApiArgs <モード>,<引数>,...`（引数はカンマ区切りの 1 つの文字列）。

```powershell
$G = 'D:\Dev\Kuzukey\engine\rust\crates\kana-kanji-converter\tests\golden'
$E = 'D:\Dev\Kuzukey\engine\Sources\KanaKanjiConverterModuleWithDefaultDictionary'
pwsh -NoProfile -File run.ps1 -Target ApiGolden -ApiArgs "api,$G\api_golden.json,$G\api_inputs.json,$E\azooKey_dictionary_storage\Dictionary,$E\azooKey_emoji_dictionary_storage\EmojiDictionary\emoji_all_E16.0.txt"
pwsh -NoProfile -File run.ps1 -Target ApiGolden -ApiArgs "template,$G\template_golden.json,$G\template_inputs.json"
pwsh -NoProfile -File run.ps1 -Target ApiGolden -ApiArgs "width,$G\api_width.json"
pwsh -NoProfile -File run.ps1 -Target ApiGolden -ApiArgs "eras,$G\api_eras.json"
```

- `api`: 入力ごとに新しい `KanaKanjiConverter(dictionaryURL:)` で `requestCandidates` を呼び、最終の候補（text・ruby・値のビット・合成長・lastMid・data 件数）を書く。`learn` なら先頭の候補を確定して学習したあとの 2 回目も書く。`parseTemplate` を通る候補の text は `TEMPLATE:<word の連結>` に置き換える（実行時刻で変わるため）。約 20 分。
- `template`: `DateFormatter` の書式（ja_JP・en_US、gregorian・japanese）を、GMT 固定の時間帯で書く。
- `width`: `applyingTransform(.fullwidthToHalfwidth, reverse:)` を U+0000–U+2FFFF の 1 文字ずつ実測する。
- `eras`: 和暦の元号の変わり目を 1 日ずつ走査して書く。

## BundleGolden（`Bundle.module` の解決の実測）

別ターゲット `BundleGolden`（既存のターゲットは変えない）。`KanaKanjiConverterModuleWithDefaultDictionary` の `Bundle.module` が Windows でどこを指すかを調べる。`Bundle.module` は対象の内側でしか見えないので、`DicdataStore.withDefaultDictionary()` が使った辞書のフォルダー（private な `dictionaryURL`）を Mirror で読む。

```powershell
pwsh -NoProfile -File run.ps1 -Target BundleGolden    # ビルドだけ
$P = '.build\out\Products\Release-windows-x86_64'    # PATH に Swift の Runtimes\6.4.3\usr\bin が要る
& "$P\BundleGolden.exe" resolve [出力 JSON]
```

出力: `Bundle.main` の場所、辞書の URL、辞書・`charID.chid` の有無、絵文字辞書が空でないか。`BundleGolden.exe` と `<パッケージ名>_<対象名>.bundle` を別フォルダーへコピーして置き方を変える実験（バンドル無し・空のフォルダー・同名のファイル・環境変数・相対パスや PATH での起動）の結果は MAP.md の「Bundle.module の解決」。生成された accessor は `.build/out/Intermediates.noindex/.../KanaKanjiConverterModuleWithDefaultDictionary-t.build/DerivedSources/resource_bundle_accessor.swift`。
