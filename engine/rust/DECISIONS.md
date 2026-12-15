# 変換エンジンの Rust 移植: 決定記録

AzooKeyKanaKanjiConverter（Swift）を Rust へ移す作業の決定。番号は付け直さない。変える場合は新しい ADR で置き換える。

## ADR-001: 最新版を移植する
Status: accepted (2026-12-12)
Context: KuzuKey（元 azooKey-Windows）が固定しているエンジンは `7d5dd99`（2025-03-18）で、最新の `6da8174`（2026-11-29）より 394 コミット古い。
Decision: `6da8174` を移植の元にする。
Consequences: 古い版との差分を後から移植し直す手間がなくなる。KuzuKey の Swift サーバー（`server-swift`）とは版がずれるため、切り替え時に API の違いを吸収する必要がある。

## ADR-002: 元のソースを `engine/` に置き、Rust は `engine/rust/` に置く
Status: accepted (2026-12-12)
Context: rust-anything のアプリ全体の移植は、元のリポジトリの直下に `rust/` を作る前提。
Decision: `6da8174` のソースを `engine/` へコピーし（`.git` と `.github` は除く）、比べるための元として残す。移植成果は `engine/rust/` に置く。
Consequences: KuzuKey のリポジトリ1つで完結する。`engine/` の Swift は参照用で、KuzuKey のビルドには使わない。辞書のサブモジュール（`Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage` = `b96b783`、`azooKey_emoji_dictionary_storage` = `67b8226`）は、コミット時に gitlink として登録する。

## ADR-003: `anco` の入出力で動作の同一性を確かめ、ライブラリも出す
Status: accepted (2026-12-12)
Context: rust-anything の単位ごとの記録は Swift のトップレベル関数しか扱えず、エンジンで橋渡しできるのは `EfficientNGram` の1関数だけ。エンジンには CLI `anco`（`Sources/CliTool`）がある。
Decision: `anco` を外から動かして記録し（`app record`）、Rust 版を同じケースで再生（`app replay`）して確かめる。完成した Rust 版は KuzuKey のサーバーから使うライブラリ crate としても公開する。
Consequences: 記録できるのは `anco` から届く機能に限られる。届かない機能は Swift のテストを Rust のテストへ移して確かめる。

## ADR-004: Swift for Windows を導入する
Status: accepted (2026-12-12)
Context: 元のエンジンを動かして記録するには Swift ツールチェーンが要る（Package.swift は swift-tools-version 6.1）。
Decision: winget の `Swift.Toolchain` をこの PC に入れる。
Consequences: 数 GB のディスクを使う。Visual Studio の C++ ビルドツールと Windows SDK も要る。

## ADR-005: 移植する範囲
Status: accepted (2026-12-12)
Context: エンジンには変換本体のほか、N-gram の学習ツールと辞書作成の開発者向けコマンドがある。
Decision: 変換の本体、Zenzai、ユーザー辞書と学習、`anco` の変換系コマンドを移植する。`EfficientNGram` の Trainer と、辞書を作る開発者向けコマンド（`anco dict build` など）は移植しない。
Consequences: 移植しない機能は `MAP.md` の範囲外に書き、obligations では本人の判断で除外する。

## ADR-006: 依存ライブラリの代替は一次資料で調べてから決める
Status: accepted (2026-12-12)
Context: CZenzBackend・ZenzBackend（llama.cpp）、swift-tokenizers（Tokenizers・Hub）、SwiftyMarisa、HeapModule に既知の Rust 代替がない。
Decision: 一次資料だけで調べ、`research/` に1依存1ファイルでまとめる。各依存を使う単位は、その調査を読んでから移植する。
Consequences: 調査が終わるまで、それらを使う単位（Zenz など）は着手しない。

## ADR-007: エラー文言は一致を求めない
Status: accepted (2026-12-12)
Context: `anco` の標準エラーの文言に依存するのは KuzuKey だけ。
Decision: `app record` は `--stderr status-only` で記録し、終了コードが一致すればよい。
Consequences: エラー文言の違いは不具合として扱わない。

## ADR-008: wave ごとに止まって報告する
Status: accepted (2026-12-12)
Decision: wave 0〜3 のそれぞれが終わるたびに、gate・replay の結果、fallback の割合、残りを本人に報告し、続行の了承を得る。

## ADR-009: 全部の確認に通ってから一度に切り替える
Status: accepted (2026-12-12)
Decision: Rust 版が `app lift` まで通るまで、KuzuKey は Swift 版のエンジン（`server-swift`）で動かす。通ったらまとめて Rust 版に切り替える。
Consequences: それまでは Swift のビルド環境が KuzuKey の開発に必要なまま残る。

## ADR-010: 同点の候補の順序は既知の差として受け入れる
Status: accepted (2026-12-12)
Context: スコアが同じ候補の並びは、元の実装でも実行ごとに変わる（Swift の Dictionary/Set の順序がハッシュの乱数で決まる。`SWIFT_DETERMINISTIC_HASHING=1` で順序が変わることを実測した）。上位 N 件で切ると、どの候補が入るかも変わる。記録の2回では揺れが出ず、replay で初めて失敗するケースがある。
Decision: Rust 版は同点を決まった規則（辞書に出てきた順）で並べる。元の実装を何度も動かして揺れが出たケースを洗い出し、その揺れた行だけをケース側でワイルドカードにする（一覧は `app-cases/known-ties.md`）。ポート側の出力には手を入れない。
Consequences: 揺れた行の中身は replay で確かめられない。そこは同じ入力に `--report_score` を付けたケースで、同点であること（スコアが等しいこと）を確かめる。

## ADR-011: Windows の N-gram はまずダミーを再現する
Status: accepted (2026-12-12)
Context: 元の実装は Windows で SwiftyMarisa を使わず、EfficientNGram の推論は全部の語を確率 1/6000 とするダミーになる（`Sources/EfficientNGram/Inference.swift:243-263`）。記録は Windows で取ったので、ダミーの挙動が入っている。
Decision: Rust 版もまず Windows ではダミーを再現し、記録と一致させる。本物（`rsmarisa` で `.marisa` を読む。research/SwiftyMarisa.md）は、全部の確認が通った後に別の変更として足す。
Consequences: 本物を足すときは、変わるケースを `known-diffs` に理由つきで挙げ、本人の了承を得る。

## ADR-012: 型だけの単位は、元のテストを Rust へ移して確かめる
Status: accepted (2026-12-12)
Context: Swift で rust-anything が単位ごとに記録・比較できるのはトップレベル関数だけで、エンジンでは EfficientNGram と SwiftUtils の一部しかない。`anco run` は変換全体が揃うまで Rust へ切り替えられない（wire できない）。
Decision: 各単位の完了は、その単位に当たる Swift のテスト（XCTest）を Rust のテストへ移して通すことで確かめる。トップレベル関数は、さらに `gate` を通す。`anco` の 577 件の replay は、変換全体が揃った時点で確かめる。
Consequences: wave の報告で、型だけの単位の「完了」は「テストを移して通した」であり、「記録と一致した」ではないと明記する。元のテストの Windows での通り方を基準として取っておく。

## ADR-013: Rust の crate は Swift のモジュール（target）ごとに分ける
Status: accepted (2026-12-12)
Context: `bridge` は SwiftUtils でも全部の公開関数を拒否した（多重定義とジェネリック）。単位ごとの crate は使えない。KanaKanjiConverterModule の中の単位は internal のアクセスで互いに参照し合っており、単位ごとに crate を分けると循環する。
Decision: `engine/rust/` を cargo workspace にし、Swift の target に合わせて `swift-utils`・`efficient-ngram`・`kana-kanji-converter`・`kana-kanji-converter-default-dictionary` の crate を置く。MAP の単位は crate の中のモジュールとして移す。`rust/app`（front-door）がこれらを使う。
Consequences: 単位の状態は MAP で管理し、crate 単位では管理しない。

## ADR-014: obligations の未記録の公開関数6個を除外する
Status: accepted (2026-12-12)
Context: `obligations --check` に、記録できない公開関数が6個残った。EfficientNGram の `generateText` と Trainer の3関数は ADR-005 で範囲外。SwiftUtils の `debug`・`withMutableValue` は bridge が扱えない（ジェネリック・クロージャ）が、移植して単体テストで確かめた。
Decision: 6個とも obligations から除外する（本人の判断）。
Consequences: `debug`・`withMutableValue` の確認は Rust の単体テストだけになる。実際の除外は `obligations waive` が書いた ADR-018・ADR-019 に記録した。

## ADR-015: rsmarisa と C++ marisa-trie の互換を今確かめる
Status: accepted (2026-12-12)
Context: research/SwiftyMarisa.md は、rsmarisa が C++ 製の `.marisa` を読めるかを未検証とした。Windows の N-gram は ADR-011 でダミーのため、wave 1 で marisa を使う単位は無い。
Decision: wave 1 の間に、SwiftyMarisa 同梱の C++ marisa-trie をビルドし、rsmarisa と互いのファイルを読み合わせる実験をする（本人の判断）。
Consequences: 結果は research/SwiftyMarisa.md に追記する。本物の N-gram を足すのは ADR-011 のとおり後の別の変更。

## ADR-016: wave 0 の Unicode の既知の差2つを受け入れる
Status: accepted (2026-12-12)
Context: 書記素分割（Swift が Extend としない37スカラーと、子音の無い Virama の後の列）と、`replacing_occurrences` の U+0344 の3件が Swift と違う（MAP.md）。
Decision: 既知の差として受け入れる。テストは差の件数を固定したまま残す（本人の判断）。
Consequences: これらの文字を含む入力では、変換の結果も Swift と違いうる。

## ADR-017: Zenzai は「Zenzai なしのケースだけ厳密一致」で確かめる
Status: accepted (2026-12-12)
Context: Zenzai の結果は GPU・スレッド数・llama.cpp の版で変わりうる（research/ZenzBackend.md 5.3）。記録した 577 件はすべて Zenzai なしの anco で取った。
Decision: Zenzai なしのケースは記録と厳密に一致させる。Zenzai は Swift のテストを移すことと、CPU 固定で上位候補が一致するかを見ることにとどめる（本人の判断）。MAP.md の未決の問いを閉じる。
Consequences: Zenzai の数値の下位桁の違いは不具合として扱わない。

## ADR-018: Waive 4 obligations
Status: accepted (2026-12-12)
Context: no recorded case exercises 4 obligations: `export:Sources/EfficientNGram/Inference.swift#generateText`, `export:Sources/EfficientNGram/Trainer.swift#readLinesFromFile`, `export:Sources/EfficientNGram/Trainer.swift#trainNGram`, `export:Sources/EfficientNGram/Trainer.swift#trainNGramFromFile`
Decision: waived, because ADR-005 で範囲外（Trainer と generateText は移植しない）。本人が ADR-014 で除外を決めた
Consequences: `app lift` no longer stops on them, and nothing proves the lifted program reproduces them; delete the entry from the decisions file to make them block again

## ADR-019: Waive 2 obligations
Status: accepted (2026-12-12)
Context: no recorded case exercises 2 obligations: `export:Sources/SwiftUtils/Debug.swift#debug`, `export:Sources/SwiftUtils/WithMutableValue.swift#withMutableValue`
Decision: waived, because bridge が扱えない（ジェネリック・クロージャ）。移植済みで Rust の単体テストで確かめた。本人が ADR-014 で除外を決めた
Consequences: `app lift` no longer stops on them, and nothing proves the lifted program reproduces them; delete the entry from the decisions file to make them block again


## ADR-020: 辞書のバンドルが無いときはエラーを返す
Status: accepted (2026-12-12)
Context: Swift の `Bundle.module` は、辞書のバンドルが見つからないと `fatalError` でプロセスごと異常終了する（Windows の終了コード 0xC000001D）。client の DLL は全アプリに読み込まれるので、止めると他のアプリを巻き込む（AGENTS.md）。記録した anco の577件に、この異常終了のケースは無い。
Decision: Rust は `Err(DefaultDictionaryError::ResourceBundleNotFound { searched })` を返す。元と違う挙動として本人が受け入れた。辞書のフォルダーを引数で受け取る形も公開する。
Consequences: anco を Rust につなぐ wave 3 で、辞書が無いときの終了コードが Swift と変わりうる。replay には現れないので、wave 3 で確かめる。
## ADR-021: anco の変換系コマンドは別 crate に移し、辞書は glue が探す
Status: accepted (2026-12-12)
Context: wave 3 で `Sources/CliTool` の run・session・evaluate・zenz_evaluate を Rust にする。ライブラリ crate（ADR-013）は辞書のフォルダーを引数で受け取る形で、バンドルの場所は呼び出し側が決める。元の anco には swift-argument-parser の解析・文言が付いていて、clap の自動文言とは違う。
Decision: `crates/anco-cli` に、swift-argument-parser の解析（`SplitArguments`・`LenientParser`・エラー文言）を最小限で移して使う。`rust/app` の clap は argv をコマンドへ振り分けるだけにして、生の argv を `anco_cli::run` に渡す。辞書バンドルは glue が `RUST_ANYTHING_DICTIONARY_BUNDLE`、無ければ `RUST_ANYTHING_REPO`（既定はこのリポジトリ）の `.build/out/Products/Release-windows-x86_64/…bundle` から決めて `Environment` で渡す。見つからなければ ADR-020 のとおりエラー（終了コード 1）。元が異常終了する経路（負の `--config_n_best`、`--config_typo_ngram_n 0`、`zenz_evaluate` の不正な `--zenz`）も `Err` で終了コード 1 にする。`dict`・`ngram`・補完スクリプトは ADR-005 のとおり元に任せる。
Consequences: 配布時のバンドルの置き場所は決まっていないので、glue の探し方は仮。クラッシュ経路の終了コードは元の 29 から 1 に変わる（replay に現れない）。

## ADR-022: Attest 6 families: export, command, flag, route, env, error-path
Status: accepted (2026-12-12)
Context: the ledger cannot prove these families complete (`export`: partial, 6 listed, 4 not listed; `command`: unknown, 0 listed, 4 not listed; `flag`: unknown, 0 listed, 4 not listed; `route`: unknown, 0 listed, 4 not listed; `env`: unknown, 0 listed, 4 not listed; `error-path`: unknown, 0 listed, 4 not listed)
Decision: attested by a person, because 本人が確認して署名した。export は移植済みで外した6件を除き Rust のテストで確かめた。command・flag・route・env・error-path は検出器が無いので、anco の6コマンドと28オプションを元の実出力と突き合わせ、環境変数と異常終了の箇所は Grep で確かめた。dict と ngram は ADR-005 で範囲外のまま元に任せている
Consequences: `app lift` accepts the families as they are listed today; the attestation stops holding as soon as the ledger of any of them changes, and a new one is then needed


## ADR-023: anco の異常終了の経路は、エラーを返す形で受け入れる
Status: accepted (2026-12-13)
Context: 元の Swift が異常終了（終了コード 29）する経路がある。Rust では異常終了せず、エラーを標準エラーに出して終了コード 1 にしている。記録した577件にこれらの経路は無く、replay には現れない。
Decision: 次の経路は、Rust がエラーを返す形で受け入れる（本人の判断）。`--config_n_best` に負の値を渡す場合、`session` で `:tc` と `--config_typo_ngram_n 0` を使う場合、`zenz_evaluate` の `--zenz` が空または `[` で始まって `]` が無い場合。辞書のバンドルが無い場合は ADR-020 のとおり。`NSError` の中身のキー順は、元が実行ごとに変わるので Rust は固定順にする。
Consequences: これらの経路の終了コードは 29 から 1 に変わる。元と同じ終了コードに戻すときは、新しい ADR で決める。

## ADR-024: dict と ngram も Rust に移し、lift する（ADR-005 を一部取り消す）
Status: accepted (2026-12-13)   (supersedes ADR-005 の「Trainer と dict build は移植しない」の部分)
Context: wave 3 の時点で anco の fallback は変換系のコマンドで 0%、残りは `dict` と `ngram` だけ。lift（元を消して純 Rust にする）にはこの2つも要る。
Decision: `anco dict`（build・read）と `anco ngram`（train・inference）、`EfficientNGram` の Trainer と generateText を Rust に移し、lift する（本人の判断）。Windows の元は `#if canImport(SwiftyMarisa) && Zenzai` の外のビルドなので、Trainer などは元の Windows ビルドの挙動を再現する（ADR-011）。
Consequences: ADR-018 の除外4件（generateText・readLinesFromFile・trainNGram・trainNGramFromFile）を取り消し、obligations に戻す。MAP.md の範囲外の節と、NGramCommands・DictCommands の行を wave 4 として開く。lift の前にもう一度、記録したケースの追加・独立審査・報告を行う。

## ADR-025: dict・ngram・help・補完の移し方（正規表現・停止・アセット）
Status: accepted (2026-12-13)
Context: wave 4 で `anco dict`・`ngram`・`help`・補完・ダンプを移した。Windows の元（Zenzai なし）は、`ngram train` が `fatalError`、`ngram inference` が "[Error] Unsupported" を出すだけ。`dict read` は Swift の `Regex` を使い、並びに `sorted(by:)` を使う。
Decision: (1) 元の Windows ビルドの挙動だけを移し、本物の Trainer・推論は足さない（ADR-011）。(2) `ngram train` と、元が範囲外参照で止まる `dict build` の形は、標準出力を出さず stderr に1行、終了コード `-1073741795` で終わる（`Outcome::Crash`。ADR-023 の exit 1 にはしない。元の終了コードのまま記録と一致させるため。変えるかは本人の判断。本人が元のままで確定した）。例外として、辞書の書き出し中の停止（範囲外の値）は、Rust の panic 文が先に stderr に出るので複数行になる（文言は ADR-007 の範囲）。(3) 正規表現は `fancy-regex` 0.21（先読み・後方参照・所有量指定子）を使い、Swift 専用の構文は `translate_pattern` で直す。上下限が逆の繰り返し（`{2,1}`）は 0.19 以降が受け付けるので、`whole_match_regex` で誤りにする。再現できないもの: 後方先読み（元もエラー）、`.` は元が書記素・Rust はスカラー、`\X` は近似、構文エラーの文言（ADR-007）。(4) `sorted(by:)` は `_stableSortImpl` を逐語で移す（ruby の比較子は狭義弱順序でないため）。(5) `help`・補完・ダンプの本文は元の実出力を `src/assets/` に置いて埋め込む（lift 後も実行時に読むファイルは無い）。(6) 複数シャードの `dict read`（例 ヲ）は元が実行ごとに順序を変えるので記録せず、Rust は初出順（ADR-010）。
Consequences: 記録 147 件（`w4-*`）の `dict read` は `Sources/.../azooKey_dictionary_storage/Dictionary` の絶対パスを含み、そのフォルダーを消すとケースが壊れる。停止を記録した `w4-train-*` と `w4-build-*-stops` の stderr は `across_lines`（スレッド数で揺れるバックトレース）なので、lift 後の `cargo test` ではスキップされる。`trainNGram`・`readLinesFromFile` は Windows の元に無く、bridge も記録もできない。

## ADR-026: Waive 2 obligations
Status: accepted (2026-12-12)
Context: no recorded case exercises 2 obligations: `export:Sources/EfficientNGram/Trainer.swift#readLinesFromFile`, `export:Sources/EfficientNGram/Trainer.swift#trainNGram`
Decision: waived, because Windows の元は Zenzai なしのビルドで、この2関数は #if canImport(SwiftyMarisa) && Zenzai の中にありコンパイルされない。bridge も記録もできない。本物の Trainer は移さない（ADR-011、ADR-025）。本人が除外を判断した
Consequences: `app lift` no longer stops on them, and nothing proves the lifted program reproduces them; delete the entry from the decisions file to make them block again

## ADR-027: lift を手作業で行う（anco-cli は gate を通せない）
Status: accepted (2026-12-13)
Context: `rust-anything app lift` は `anco-cli` の gate が通らないと止まる。`anco-cli` は wave 3 で `app wire --skip-gate` を使って wire した（`rust-anything log` に記録）。元の単位 `Sources/CliTool/` は関数を export していないので `bridge` できず、crate に `rust-anything.json` が作れない。ほかの crate（efficient-ngram など）も `bridge` で作っていない。
Decision: 本人の判断で、ツールの lift が行う手順を手作業で行った。(1) `rust/app` から元への fallback（`original.rs`・`cli.rs`・`units/`）と環境変数による切り替えを消し、`main.rs` が `anco-cli` を直接呼ぶ純 Rust にした。clap の依存も外した。(2) `Outcome::Fallback` を `anco-cli` から消した。(3) `tests/app_cases.rs` を足した。記録ケースを trycmd で `cargo test` に流す。`stderr = "status-only"` の設定どおり `.stderr` は比べず、記録した一時フォルダーの絶対パスは `[CWD]` に読み替え、`unordered`・`across_lines` のケースは replay に任せる（記録ケース自体は書き換えず、コピーに対して行う）。(4) gate は通っていない。`rust-anything app lift` は今後も gate で止まる。(5) 引数が Unicode として不正（孤立サロゲート）のとき、元は引数の取り込みでアクセス違反（0xC0000005）になる（実測）。Rust は U+FFFD にして実行する。本人がこの差を受け入れた。
Consequences: 純バイナリの replay は 724/724 一致（release ビルド）。`rust-anything app drift` は lift 後の CI 用なので、使えるかは未確認。辞書バンドルは、環境変数 `RUST_ANYTHING_DICTIONARY_BUNDLE` が無ければ元の Swift のビルド出力（`.build/.../*.bundle`）から読むままで、元のビルドを消すと辞書が見つからない（配布時の置き場所は別の判断）。

## ADR-028: ADR-022 の理由文の「dict と ngram は範囲外」は古い
Status: accepted (2026-12-13)
Context: ADR-022 の attest の理由文（`obligations-decisions.toml` と ADR-022 の本文）に「dict と ngram は ADR-005 で範囲外のまま元に任せている」とある。その後 ADR-024 で dict と ngram を範囲に戻し、wave 4 で移した（ADR-025）。`rust-anything obligations attest` は、台帳が変わっていない family の再 attest を断る（`nothing to attest ... the ledger has not changed since`）。attest が書いた記録は手で直さない決まりなので、理由文は直せない。
Decision: 本人が理由文の書き直しを了承した。ツールが書き直せないので、ADR-022 の理由文のうち「dict と ngram は範囲外」の部分は、この ADR で置き換える。attest が確かめた範囲は、`anco` の 6 コマンド（run・session・evaluate・zenz_evaluate・dict・ngram）と 28 オプションを元の実出力と突き合わせたもの、環境変数と異常終了の箇所を Grep で確かめたもの。dict と ngram のコマンドとオプションは、wave 4 で記録ケース 147 件（`w4-*`）で突き合わせた（ADR-025）。
Consequences: ADR-022 と `obligations-decisions.toml` の文言は古いまま残る。読むときはこの ADR を優先する。台帳が変わって attest が外れたら、新しい理由文で attest し直す。

## ADR-029: KuzuKey の server を Rust エンジンに直結し、最初のインストーラーは Zenzai なしにする
Status: accepted (2026-12-13)
Context: KuzuKey の `crates/server` は Swift の `server-swift`（`azookey-server.dll`）を FFI で呼んでいた。移植が終わった（ADR-027）ので、Windows のインストーラーを Swift・llama なしで作りたい。Rust 側の Zenzai は、実モデルでの確認が一度もなく（`zenzai` feature の cmake ビルドもこの PC では未実施）、upstream の llama.cpp は Zenz の文字単位トークナイザー（`gpt2-small-japanese-char`）の pre-tokenizer を持たない見込み。GPU の切り替えは、launcher が `llama_*` の DLL を PATH に足す方式で、静的リンクの Rust 版では効かない。
Decision: 本人の判断で、(1) `crates/server` は `kana-kanji-converter`・`kana-kanji-converter-default-dictionary`・`swift-utils` を path 依存で直接呼ぶ（FFI なし。ルートの workspace は `exclude = ["engine"]`）。(2) 最初のインストーラーは Zenzai を含めない。feature `zenzai` なしのビルドは常に `ZenzaiMode::off()` で、`llama_*`・`zenz.gguf` を同梱しない。設定アプリは `%APPDATA%\Azookey\zenz.gguf` が無ければ Zenzai のスイッチを無効にして理由を示す。(3) 辞書は exe の隣の `Dictionary`・`EmojiDictionary\emoji_all_E15.1.txt`（`engine/` のサブモジュールから `build/` へコピー）を引数で渡し、`RUST_ANYTHING_DICTIONARY_BUNDLE` には依存しない。(4) インストーラーは Inno Setup のまま（Velopack は、管理者権限と x64・x86 の COM/TSF 登録の手段が無いため使わない）。上書きインストールでは、旧版の Swift・llama・zenz のファイルと辞書を `[InstallDelete]` で消して入れ直す。(5) IPC の契約（proto・パイプ名・SDDL）と `settings.json` の形式は変えない。`LearningType::Nothing` で学習ファイルを作らない。(6) `corresponding_count` は、エンジンの `ComposingCount` を打った生の文字数に直して返す。独立セグメントの途中を指す `SurfaceCount` は近似になる（テストで固定）。
Consequences: 変換結果は Swift 版と同じとは限らない（エンジンの版が上がった分の差と、ADR-010・016 の受け入れた差）。Zenzai は、トークナイザー方針の ADR・実モデルでの推論確認・GPU の扱い（バックエンドごとに server の exe を分けるなど）が決まるまで使えない。`server-swift` と、その辞書サブモジュールは、CI（Rust #8）が通った後に削除した。実機でのインストール・IME の動作は、専用環境で未確認。

## ADR-030: Zenzai は CPU 専用で server に静的リンクし、モデルを同梱する。fork の語彙は読み込み時の上書きで再現する
Status: accepted (2026-12-13)
Context: ADR-029 で Zenzai を外した。残っていた問いは、Zenz の GGUF が `tokenizer.ggml.pre = "gpt2-small-japanese-char"` で、上流の llama.cpp（`llama-cpp-2` 0.1.161 が持つもの）は `unknown pre-tokenizer type` で読み込みに失敗すること（実測）。azooKey の fork（`ebfced6c5`）の差分は、(a) その pre-tokenizer を GPT-2 と同じ分割にする、(b) 特殊トークンを `unk=0`・`pad=1`・`bos=2`・`eos=3` に固定し GGUF の値を読まない（GGUF は `bos=1`・`eos=2`）、(c) BPE の出力の `Ġ`（空白）・`Ċ`（改行）を `[UNK]` にする、の 3 つだけ。(c) はエンジンが先に空白を U+3000 に、改行を空に置き換える（`preprocess_text`）ので通常の入力では表に出ない。`llama-cpp-2` の `LlamaModelParams::append_kv_override` は文字列と整数の上書きに対応している。
Decision: 本人の判断で、(1) 最初の版の Zenzai は CPU 専用（`zenzai-cpu`。llama.cpp を静的リンクし、OpenMP と GPU バックエンドは無し）にし、モデル `zenz-v3-small-gguf` の `ggml-model-Q5_K_M.gguf`（CC BY-SA 4.0、約 72 MB、固定リビジョン `d48369e`）をインストーラーに同梱する。(2) fork は使わない。`Model::load` はまず元と同じに読み、失敗したときだけ、`tokenizer.ggml.pre = gpt-2`、`unknown/padding/bos/eos_token_id = 0/1/2/3` の上書きを付けて読み直す（`FORK_VOCAB_OVERRIDES`）。GGUF のファイルは書き換えない。(3) 確認: 同じ入力のトークン列を、fork（`10131b2`）の `llama-tokenize --ids --no-bos --no-escape` と比べ、zenz-v3-small で 270 行（日本語・ASCII・私用領域・絵文字・全角空白）が完全に一致した。実モデルでの変換は、server のテスト（環境変数 `KUZUKEY_ZENZ_GGUF`）で、Zenzai ありの候補が変わり 1 入力 1 秒以内（release で約 0.03〜0.04 秒、Zenzai なしは 0.01〜0.02 秒）であることを確かめた。`llama-cpp-sys-2` は `GGML_NATIVE=OFF` でも、ggml の cmake が SSE4.2・AVX・AVX2・BMI2・FMA・F16C を既定で ON にする（独立審査で判明。AVX2 を指定しても速さが変わらなかったのはこのため）。そこで、server は `shared::cpu_supports_zenzai()`（実行時の CPU 判定）が偽なら Zenzai を使わず、設定アプリも同じ判定でスイッチを無効にする。(4) 設定の `backend` は読み書きの形式のために残すが、反映しない。launcher の `llama_*` の PATH の処理と、設定アプリのバックエンドの選択・`check_capability` は消した。設定アプリは、`%APPDATA%\KuzuKey\zenz.gguf`（Inno の導入先。設定アプリ自身は別のインストーラーで `%LOCALAPPDATA%` に入る）があり、CPU が前提を満たすときだけ Zenzai のスイッチを有効にする。(5) 既定は無効のまま（`enable = false`）。(6) モデルは `cargo make fetch_zenz` が固定リビジョンから取り、SHA-256 を照合して `build/` に置く。表記は `NOTICE.md`、設定アプリの「このソフトについて」、インストール先の `NOTICE.md` に載せる。
Consequences: 上流の llama.cpp が `gpt2-small-japanese-char` を後から知って元の読み込みが成功しても、`tokenizer.ggml.pre` が fork 専用の値なら上書きつきで読み直す（特殊トークンの ID が fork と違うため）。上流が BPE の分割を変えると fork とずれる恐れがあるため、`loads_fork_only_pre_tokenizer_with_the_forks_vocab`（モデルがあるときだけ動く）で fork の出力に固定している。fork の `[UNK]` 化は再現しない（空白・改行を前処理なしで渡す経路があると、元は `[UNK]`、こちらは落とす）。ビルドに CMake と libclang が要る。AVX2 などの無い CPU では Zenzai は使えない（変換は Zenzai なしで動く）。`append_kv_override` は呼ぶたびに標準エラーへ `saved ptr` を出す（llama-cpp-2 の実装。無害）。GPU（CUDA・Vulkan）、他のモデル、実機での体感の速さと精度は未対応・未確認。

## ADR-031: zenz-v3.5 は llama.cpp に構造を移植して読む（llama-cpp-sys-2 の写しを持つ）
Status: accepted (2026-12-14)
Context: zenz-v3.5-xsmall の構造（`zenz-hc4`: 4 本の残差ストリームを持つ HC4、Engram、MoE）は上流の llama.cpp に無く、azooKey の改造版（azooKey/llama.cpp PR 1）だけが読める。改造版は古い llama.cpp が土台で、`llama-cpp-2` 0.1.161 と組めない。
Decision: 本人の判断で、(1) `llama-cpp-sys-2` 0.1.161 を `third_party/llama-cpp-sys-2` に写し、`[patch.crates-io]` で差し替える。(2) 改造版の計算は ggml の組み込み演算だけで `src/models/zenz-hc4.cpp` に書き直し、ggml 本体は変えない。(3) 同梱モデルを `zenz-v3.5-xsmall-gguf` の Q8_0（リビジョン `3f1dd14`、約 58 MB）に替える。
Consequences: AJIMEE-Bench（200 問、貪欲）の正解は、改造版で v3-small 149・v3.5-xsmall 150、移植版の v3.5-xsmall は 149（重みを F32 に戻すと改造版と出力が一致するので、差は量子化したまま計算する経路の丸めの違い）。200 問の処理時間は Ryzen 7 5800U で v3-small 約 21 秒、v3.5-xsmall 約 4.5 秒。`llama-cpp-2` を上げると差し替えは警告だけで外れ、モデルが読めなくなる（Zenzai が効かなくなる）。上げるときは移植し直すので、Dependabot では 2 つの crate を対象から外した。llama.cpp の更新（不具合・安全性の修正を含む）は自動では入らない。

## ADR-032: 前の打鍵で選んだ表記は、最後の 1 語を引き継がない（本家と違う挙動）
Status: accepted (2026-12-14)
Context: Zenzai は前の打鍵で選んだ候補の語を、次の変換の先頭の制約にする。打ち途中の読みで選んだ最後の語（「きょうはいいて」の「て」）が固定され、続きを打っても変わらない。zenz-v3.5-xsmall では、1 打鍵ずつ打つと「今日はいいてんき」、まとめて変換すると「今日はいい天気」になった。審査回数（`inference_limit`）を 10 にしても直らない。本家 `6da8174` の `getReplaceableConstraint` も同じ処理。
Decision: 本人の判断で、`get_replaceable_constraint` は引き継ぐ語から最後の 1 語を外す。利用者が受け入れた予測候補の固定（`fixing_prefix`）は変えない。
Consequences: 22 文を 1 打鍵ずつ入力した比較で、変わったのは上の文だけで、1 打鍵の平均時間は約 5.7 ms のまま。`kyouhatenki` は 1 打鍵ずつだと「今日はてんき」のまま（原因は未確認）。本家を取り込むときは、この違いを残すか確かめる。

## ADR-033: ユーザー辞書を LOUDS のキャッシュにして引く
Status: accepted (2026-12-15)
Context: 動的ユーザー辞書（`import_dynamic_user_dictionary`）は、打鍵ごとに全語を線形に調べるので、語数に比例して重い。エンジンには本家由来の LOUDS のユーザー辞書の経路（`load_louds("user")`、`user{N}.loudstxt3`、短縮よみは `user_shortcuts`）が既にあるが、server は使っていなかった（`shared_container_url` に `./test` を渡していた）。
Decision: server は読んだ語を、内容のハッシュを名前にしたフォルダー（`user_dictionary_cache`）へ LOUDS で書き出し、そのフォルダーを `shared_container_url` に渡す。同じ内容なら作り直さない。エンジンには次を足した。(1) `DicdataStore::split_user_dictionary_entries`: LOUDS に書ける語と書けない語（タブ・空の読み、`charID.chid` に無い文字、同じ読みが 65535 件を超えた分）に分ける。書けない語は動的辞書に残す。(2) `DicdataStore::export_user_dictionary`（`KanaKanjiConverter` からも呼べる）: `user` と `user_shortcuts` を書く。`char_id_map` は使わず、ストアの文字 ID を使うので、`expect` で止まらない。(3) `DicdataStoreState::user_dictionary_shard`: `memory_shards` と同じ形で、`user{N}.loudstxt3` のバイト列を初回だけ読んで覚え、`update_user_dictionary_url` で LOUDS を捨てるときに一緒に捨てる。作れなかったとき（`charID.chid` を読めない、フォルダーを作れない、書き出しや名前の付け替えの失敗）は、全語を動的辞書に入れる従来の経路に戻る。
Consequences: 動的辞書と違う挙動を受け入れる。(1) 誤り訂正で当たったユーザー語は、動的では評価を減点していた（`adjusted_data`）が、LOUDS では既定辞書と同じく減点しない。(2) ラティスでの並びは、動的が全ノードの前、LOUDS は先頭文字の辞書の後で `memory` の前になる。効くのは同点のときだけ。(3) 予測は、動的が完全一致を含み件数無制限で最後に足すのに対し、LOUDS は子孫だけ（打ちかけのローマ字が無いときは完全一致を含まない）で上限 700 件。打ちかけのローマ字があるときは予測に出る。同じ辞書（約 20 語）を 11 通りの入力で 1 打鍵ずつ送った比較（`crates/server/tests/conversion.rs`）では、候補列が違ったのは打ち間違いの補正が絡む 10 打鍵だけで、どれも (1)(2) と、候補の件数の上限で押し出される差だった。他の打鍵は完全に一致した。計測（release、Zenzai なし、合成辞書、`crates/server/tests/user_dictionary_bench.rs`）: 1 打鍵の平均は、5 万語で動的 27〜36 ms → LOUDS 1.8〜2.4 ms、10 万語で 56〜74 ms → 2.2〜2.5 ms（ユーザー辞書なしは 2.2 ms）。読み込みは、10 万語でキャッシュなし 0.56 秒（分類 0.07 + ハッシュと書き出し 0.49）、キャッシュあり 0.12 秒、動的は 0.009 秒。既定辞書に無い `louds/user{N}.loudstxt3` を開く失敗は 1 回 7 µs で目立たない。 製品のユーザー辞書の上限は、当初 5000 語（`shared::user_dictionary::MAX_ENTRIES`）だった。そのときの値は次のとおり（5000 語、うち短縮よみ 5%、1 回ずつの計測）。読み込みは、動的 0.4 ms、キャッシュなし 27.7 ms（分類 3.8 + ハッシュと書き出し 24.0）、キャッシュあり 3.8 ms。1 打鍵の平均は、固定文で動的 5.2 ms → LOUDS 2.7 ms、ユーザー語を含む文で 5.2 ms → 1.8 ms（ユーザー辞書なしは 2.2〜2.4 ms）。この変更の後、上限を 10 万語に上げた（大量の辞書を入れられるようにするため）。上の 5 万・10 万語の値が、その範囲の実測である。同じ読みの語が 65535 件を超えることは、10 万語でも同じ読みの語がそこまで偏らない限り起きないので、`split_user_dictionary_entries` の分類はまれにしか働かない安全策である。

## ADR-034: カタカナの 1 語を途中で切る英字の語を、Zenzai に選ばせない（本家と違う挙動）
Status: accepted (2026-12-15)
Context: 直前の文字が「C++」のとき、「らんたいむふようです」が「LANタイム不要です」になった。辞書だけの変換は「ランタイム」を 1 語で選ぶが、zenz-v3.5-xsmall は英字の続きと見て「LAN」を求め、変換器が「LAN」+「タイム」を作る。さらに、打ち途中の「らんた」で選んだ「LAN」が次の打鍵の制約に残り、打ち終えても「ランタイム」に戻らない。
Decision: (1) 評価の中で、候補にあるカタカナの 1 語の先頭にモデルが英字を求めても、その英字で始まる語が語の読み全体に当たらなければ従わず、残りの token から選び直して評価を続ける（`KeptKatakanaWord`）。従わなかった英字は、別候補の制約（`alternative_constraints`）として渡す。(2) 前の打鍵から引き継いだ制約に英字があるときは、最初の候補だけを制約なしの変換と比べる。カタカナの 1 語と同じ位置から始まり、その語の途中で終わる英字の語があれば、その語までをカタカナに戻した表記を制約にする（`katakana_word_split_by_latin`）。それより前は引き継いだ表記のまま残し、固定はせず、全体をモデルに見直させる。(3) 語の読み全体に当たる英字（ウィンドウズ → Windows）、語の切れ目どおりの英字（LAN + ケーブル）は、これまでどおり使う。ユーザー辞書の語と、確定して学習した語は、途中で終わるものも含めて対象にしない（利用者が選んだ「Web」+「アプリ」を壊さない）。(4) 下書きを使い回す非 rich の経路でも、カタカナの 1 語を含む候補は下書きを作り直して判断する。
Consequences: 434 の入力と 17 語を、4 通りの左文脈で 1 打鍵ずつ入力した 1804 件を変更前と比べた。先頭の候補が変わったのは 362 件。元の先頭が一覧に無いのは 114 件で、内訳は、英字で語を切っていた先頭が直ったもの 84（「LANタイム」「Win度ー」「TeaTime」「B来る」「LANTIME」など。英字の直後で崩れていた後ろの部分も「atmを使う」から「ATMを使う」のように直る）、悪くなったもの 24（直前が英字のときの「ATM」→「AT笑む」21、「とランタイム」→「トランタイム」3）、どちらでもないもの 6（「ぢ」と「ヂ」、「公演」と「講演」など）。「AT笑む」の崩れは、変更前にも別の入力で出ている。「Webアプリ」は「ウェブアプリ」が先になる（辞書に 1 語としてあるため。確定や学習をすれば戻る）。ユーザー辞書の「あぷり = App」があると「WebApp」が「ウェブアプリ」に負ける。推論の回数は増えない。学習した語と非 rich の下書きの直しは、比較ではなく、学習を再現する個別の確認（「Webアプリ」を確定してから入力）で確かめた。採らなかった案: 英字に従った候補を作ってから断って探し直す（審査が 1 回しか残らないので後ろの直しが毎回失われ、2 語目を断れない）。英字の語から後ろを引き継がない（「ATMで」が「ATmで」になる）。比べる相手の表記で前の部分まで固定する（「彼は医者の」が「彼廃車の」になる）。辞書に 1 語として無いカタカナの複合語は対象にならない。本家を取り込むときは、この違いを残すか確かめる。
