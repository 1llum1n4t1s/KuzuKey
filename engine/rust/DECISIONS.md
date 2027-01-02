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
Status: accepted (2026-12-14)。同梱モデルは ADR-049 で替えた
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

## ADR-035: Mozc の辞書を混ぜ、辞書ごとに点数の付け方を選ぶ（本家と違う挙動）
Status: accepted (2026-12-15)
Context: Zenzai を使わない変換が弱かった。助詞を省いた文（「傘無くなった」「喉渇いた」）で、品詞のつながりの点数が合わない。Mozc の OSS 版の辞書は、単語・品詞・つながり・文頭と文末の点数をそろいで公開している（BSD 3-Clause。IPAdic と沖縄辞書を含む）。品詞の分け方はどちらも IPAdic が元で、Mozc はそれを細かくしたものと、まとめたもの（「五段動詞」）がある。
Decision: (1) 配布する辞書は `crates/dictionary` の `dictionary-build` が作る。Mozc のコスト 500 を点数 1 とし、単語とつながりは Mozc 0.8・今の辞書 0.2 で混ぜる。今の辞書だけの語は -2、Mozc だけの語は -1、`mm.binary` は 0.3 倍、文頭と文末は Mozc の `boundary.def`。(2) 今の品詞 ID（0〜1318）は変えず、Mozc だけの品詞を 1320 から足す（1319 は本家の表の予備の行）。`CIDData::base` が、足した品詞を性質の近い元の品詞に直す。品詞の種類で判定する所は必ずこれを通す。(3) 学習は `base` に直して保存する。`charID.chid` も変えない。前の版でも読める。(4) 辞書のフォルダーに `scoring.json` があるときだけ、しきい値（-19）・文末の点数・相性（ADR-036）を使う。無いとき（本家の辞書）は本家と同じ点数で、golden テストはその状態で比べる。壊れているときも本家の点数に戻す。
Consequences: 調整に使っていない Tatoeba の文の先頭候補の正解は、相性なしで 4000 文中 2708 → 2916、助詞を抜いた 2000 文で 1198 → 1281。「昨日」より「機能」、人名の「トム」より「富む」が先に出るなど、悪くなる語もある。かなと漢字の書き分け（「なん」と「何」、「おつかれ」と「お疲れ」）は語ごとに変わる。今の辞書だけのひらがなの語をさらに -2 する案は、良くならなかった（調整用の文で改善 10・悪化 26）ので入れない。変換辞書は約 97 MB。`merge_candidates`（文節をつないだ候補）と確定後の予測は、文末の点数を引かずに足すので、点数どうしを文の変換と比べない。Mozc の版を上げるときは、`scripts/Build-Dictionary.ps1` のコミットと SHA-256 を変え、`id.def` が変わっていれば `crates/dictionary/scripts/part-of-speech.ts` で対応を作り直す。

## ADR-036: 続くことの多い内容語の組に点を足す（本家と違う挙動）
Status: accepted (2026-12-15)
Context: 品詞のつながりだけでは、「傘」+「無くなった」と「課さ」+「なくなった」、「喉」+「渇いた」と「乾いた」を区別できない。
Decision: (1) 内容語（名詞・動詞・形容詞・副詞）の組が偶然より多く続く度合いを、日本語版 Wikipedia の文章（ADR-037 で Web の文章も足した）から数えて表（`affinity.bin`）にする。間の助詞・助動詞は飛ばして数え、引くときも同じにする。だから「傘が無くなった」の文章から「かさなくなった」に効く。(2) 語は、送り仮名を落とした語幹のハッシュで表す（`affinity::key`）。(3) 足すだけで、表に無い組を減点しない。1 組の上限は 6。(4) `RegisteredNode` が直近の内容語を運び、制約なし・制約つき・予測の各経路で同じように足す。(5) 表はリポジトリに置く。作り方は `crates/dictionary/data/README.md`。
Consequences: ADR-035 の辞書に足すと、調整に使っていない 4000 文で 2916 → 2970、助詞を抜いた 2000 文で 1281 → 1468（元の辞書は 2708 と 1198。比べた 6000 文で改善 842・悪化 310）。Zenzai ありの 400 文では 287 → 288 でほぼ変わらず、上位 10 件に入る文は 373 → 385。1 打鍵の平均は Zenzai なしで変わらず（約 5 ms）、ありで約 7 → 9 ms（最長は 37 → 66 ms）。Zenzai なしの起動は 90 → 170 ms。server の常駐メモリーは約 75 MB 増える（ADR-035 の分を含む）。ハッシュの衝突で無関係な組に点が付くことがある（24 ビットの照合）。この数字は Wikipedia だけの表（975,325 組、重み 1.0・上限 5）のもの。表に無い組は直らない（「かぎわすれた」は「嗅ぎ忘れた」が先）。`key` か `role` を変えたら表も作り直す。

## ADR-037: 文章の回数に、単語と隣り合う組の点数を合わせる（本家と違う挙動）
Status: accepted (2026-12-16)
Context: ADR-036 の後も、話し言葉の同音語と、助詞の前後の誤変換（品詞は正しいが、その語には付かない助詞）が残った。特定の語や文を名指しして点数を変えると、ほかの文を壊すうえに終わりが無い。全部の語に同じ式で当てる。
Decision: (1) 内容語の組は、Wikipedia に Web の文章（FineWeb-2）を足して数え直す。得点の重みは 1.2、上限は 6。(2) すぐ隣り合う内容語と助詞・助動詞・接尾などの組に、品詞のつながりから見込まれる回数との比の対数を点数として足す（重み 0.7）。少ない組は減点になる。(3) 単語の点数を、文章での品詞の中の割合に 0.5 の強さで近づける（足す値の上限は 3。`dictionary-build` が辞書に書き込む）。(4) 学習した語に 4.0 を足す（`scoring.json` の `learned`）。学習は文節を 1 語につないで覚えるので、中の語どうしに (1)(2) の点数が付かず、打ち直すと負けるため。予測も同じ点数で並べるので、同じだけ足す（文の変換では ADR-053 で上限を付けた）。(5) 式と定数は `affinity-build` の先頭、重みは `dictionary-build` の `SCORING` にある。作り方は `crates/dictionary/data/README.md`。
Consequences: 調整に使っていない Tatoeba の 4000 文で先頭候補の正解は 2956 → 3081、助詞を抜いた 2000 文で 1438 → 1495（比べた 6000 文で改善 323・悪化 141）。表は 5.2 → 22.9 MB、変換辞書は約 124 MB。組の下限の回数を 10 から 8 に下げても、20 に上げても、正解の数はほぼ同じ。学習は、64 通りの選び直しのうち次の変換で先頭に出るのが 62（前は 56）で、(4) が無いと 41 に落ちる。助詞の無い候補をほかの語の位置で選んだとき（「きょうは」で「教派」、「あしたは」で「明日派」）は、何度確定しても「今日は」「明日は」に負けて先頭に出ないことがある（前は 1 回で出た）。4.0 を 5.0 にしても残る。学習した語の影響でほかの文の先頭が変わる数は 50（前は 46）。1 打鍵ずつ入力した 800 文では、Zenzai なしで 565 → 605、ありで 561 → 564。1 打鍵の時間は 1 割ほどの増減で、常駐メモリーは約 14 MB 増える。先頭を部分確定した後の変換（`anco_session` だけが使う経路）では、確定した語との (1)(2) の点数は付かない。採らなかった案: 表に無い組の減点と、文の始まりの相性（どちらも良くならなかった）。

## ADR-038: 直前に確定した単語の続きとして変換する（本家と違う挙動）
Status: accepted (2026-12-16)
Context: Zenzai を使わない変換は、いつも文頭から始まるとみなす。文を短く区切って確定すると、「旅行に」の後の「いこう」が「以降」になる。つなげて 1 度に変換すれば正しくなる文が多い。
Decision: (1) `ConvertRequestOptions::left_words` に、左に確定した単語を渡す。左の終わり（読みで 10 文字まで）を作れる単語の並びを、表記を固定して数え（`left_context.rs`）、読みとつなげて 1 度に変換したときと同じ点数を、先頭の語の始点に入れる。最初の文節の意味のつながり（`mm.binary`）も左から見る。(2) 左の途中から読みへまたがる語（「お」の後の「待ち」に対する「お待ち」）は、左に入る分を除いた語として足す。残りの品詞は元の語の右の品詞にし、助詞などで終わるときは名詞とみなす。(3) 句点を打たずに次の文を始めた場合のために、文末の点数を足して文頭から始める道も比べる。(4) 左の単語は文章から推定しない。server が確定した候補の単語を覚え、アプリの文章の終わりと表記が合う間だけ使う。(5) 左が変わったら、前の変換の途中結果を使い回さない。(6) Zenzai で変換するときと、`scoring.json` の無い辞書（本家の辞書）では使わない。文節変換の、文節ごとの候補一覧にも使わない。(7) 学習は確定した文を 1 語にまとめて大きな点を足すので、左を作り直すときは覚えた語を使わない。辞書の語だけで作れないときだけ、点を足さずに使う。(8) F6〜F10 の表示のように、候補に無い文字列を確定したときは、client が `ClearTextRequest.unknown_text`（部分確定では空の `committed_text`）で伝え、server は覚えた左の単語を捨てる。
Consequences: Tatoeba の文を 2 つに切り、左を確定した後に右を変換した。調整に使っていない 2000 文ずつで、先頭候補の正解は、文節の境目で切ると 1634 → 1736（1 度に変換すると 1735）、どこでも切ると 1617 → 1748（同 1753）。無関係な文を左に置くと 1634 → 1639、1617 → 1601。(3) が無いと 1591 と 1555 に下がる。悪くなる例の多くは表記の違い（「取って」と「とって」）。時間は、学習なしではほぼ変わらない。長い文（読み 39 字）を 1 語で覚えて確定した後は、続きの最初の 1 打鍵だけ 1〜4 ms 増える。確定してすぐ同じ読みを打ち直したとき、覚えた候補が先頭に出るのは 40 通り中 38（左なしでは 39）。`prefix_completion.rs`（KuzuKey では使わない経路）は対象外。更新前の client が残っているアプリで、文章を読めない欄へ移ると、前の欄で確定した文の続きとみなすことがある（アプリを開き直せば直る）。

## ADR-039: 離れた前の語に合わない同音の名詞を下げる（本家と違う挙動）
Status: accepted (2026-12-16)
Context: 相性（ADR-036）は直近の内容語 1 つしか見ないので、「債務者の信用が改善し回収見込みが高まったため」の後の「さいけん」が「債券」になる。今の表を 2〜8 語前にも引くだけでは、ほとんど良くならなかった（調整用の 4000 文で +1〜+10）。間の助詞をまたいで続くことを数えた表なので、話題の近さを表していない。
Decision: (1) 離れた内容語と名詞の組を、ADR-037 と同じ文章から数え、`affinity.bin` の 3 つ目の表にする。数えるのは、直近の内容語を除いて 12 語前まで。すぐ前の文の語も含める。名詞と同じ語も数えるので、「検診の結果を見て次の検診の」のように繰り返す語の表記がそろう（除くと、繰り返す語が必ず減点される）。(2) 得点は、同じ読みの漢字の名詞どうしで比べる。左の語があるときの割合がふだんよりどれだけ多いかを語ごとに出し、いちばん合う語との差を減点にする。いちばん合う語には、次に合う語との差を正の得点として記録する。いちばん合う語は離れた語ごとに違うので、これが無いと同じ読みの名詞が全部下がり、ほかの区切りに負ける（上の例で「このさいけんか」が「この際喧嘩」になる）。合計が正でも点は足さないので、仮名の表記や、ほかの区切りに勝ちすぎない。(3) 変換では、直近を除いて 7 語前までの得点を、同じ語は 1 回だけ足す（重み 0.8、減点の上限 4.0）。`LeftWords` が左の語を運び、記号や文をまたいでも忘れない（このとき、またいだ直前の語も離れた語として見る）。確定した左の単語（ADR-038）からも続く。(4) 学習した語とユーザー辞書の語は下げない。(5) 減点だけなので、足す前から N-best に入らない並びでは表を引かない。(6) 表の形式と `scoring.json` の版を 3 に上げる。
Consequences: 表を数えたファイルとは別のファイルの文で測った。調整に使っていない 12000 文（Wikipedia と Web を半分ずつ）で、先頭候補の正解は 7505 → 7554（改善 69・悪化 20）。直前の文を確定してから次の文を変換すると、約 12400 文で改善 136・悪化 33。直る数は多くない。悪化は「講演」が「後援」になるような取り違えで、特定の語には偏っていない。Zenzai ありの 600 文では 376 → 377 で、ほとんど変わらない。文全体の変換の時間は測定の誤差の範囲。表は 22.9 → 76.4 MB、変換辞書は約 175 MB になり、server の常駐メモリーも同じくらい増える見込み（未計測）。組の条件をゆるめても効果は少ししか増えず（上の数え方を直す前の比較で、調整用の改善 70・悪化 26 が 82・29）、表が約 33 MB 増えるので採らなかった。重みは 0.6〜1.0 で正解の数がほぼ同じで、0.8 は「債権」の例が直る値から選んだ。「生活習慣病予防のため保健師の指導を交えた」の後の「けんしん」は、今の条件では「検診」のまま。合う語に点を足す案と、名詞以外も比べる案は、「作る」と「つくる」のような表記の違いを動かして良くならなかった。

## ADR-040: 1 度だけ確定したカタカナは弱く覚える（本家と違う挙動）
Status: accepted (2026-12-16)
Context: 学習の点数は 1 度目の確定でほぼ決まり、回数の差は小さい。何度も確定した「徳島太郎」があっても、「トクシマタロウ」を 1 度確定すると、次から先頭がカタカナになる。
Decision: (1) 同じ読みで、カタカナの文字がより少ない表記を 2 度以上確定しているとき、1 度しか確定していない表記には `learned`（ADR-037）を足さない。覚えること自体は変えないので、2 度目からは普通の学習になる。(2) 漢字どうしの選び直しと、ほかの表記を 2 度以上確定していない読みは、これまでどおり 1 度で効く。(3) 回数は、覚えた語の点数（`value_for_data`）から逆算する。保存の形式は変えない。保存した分とまだ保存していない分は合計する。2 つの文節だけの文は、文節の組と全体の両方で同じ語を覚えるので、1 度の確定を 1 度だけ数える（本家は、品詞も同じだと 2 度と数える）。続けて確定した前の語も、次の確定でつないで覚えるときに数え直さない（本家は数え直す）。(4) 文の変換と予測の両方で同じように扱う。まだ保存していない語は、読みがちょうど同じでも予測に出て文の変換より上に来るので、(1) に当たる語は予測から外す（文の終わりの文節では、ADR-053 で読みがちょうど同じ語をすべて外す）。`learned` が 0 の辞書（本家の辞書）では何もしない。(5) server の「覚えるまでの回数」が 2 回以上のときは、届いた回数だけ確定した語しか覚えないので、(1) を使わない（`ConvertRequestOptions::weak_one_off_katakana`）。
Consequences: 最後に使った日から 32 日を超えた語の回数は、次に使うまで保存のたびに半分になるので、長く使っていない表記は 1 度だけのカタカナに負けるようになる。

## ADR-041: 辞書の 1 語を、読みのままのカタカナや英字で途中から切らせない（本家と違う挙動）
Status: accepted (2026-12-16)
Context: 「けいぐ」が、前後に何もないと「ケイ具」、直前が英字だと「K.具」になった。server は推論の回数を 1 にしているので、モデルが辞書の「敬具」を 1 字目で断ると、求めた字（ケ・K）で始まる辞書の最良の列を、見直さないまま先頭に出す。モデルも辞書もその語を選んでいない。
Decision: ADR-034 の (2) の比較（`word_split_by_model`）を広げる。制約なしの変換の日本語の 1 語と同じ位置から始まり、その語の途中で終わる、英字か読みのままのカタカナの語がある候補は、その語までを制約なしの表記に戻す。引き継いだ制約に限らず、すべての下書きに使う。比べる相手は、そういう語がある候補が出たときだけ作る。表記が変わらない切り直し（「ラン」+「タイム」）、読み全体を置き換える語（「ケイグ」「Windows」）、ユーザー辞書の語と学習した語は対象にしない。戻しは推論の回数を減らさずに探索し直すので、1 回の呼び出しの中で、次の推論までは同じ戻し（戻した表記）を二度採らない。推論の回数に限りがあり、推論の間の戻しは重ならないので、探索は必ず止まる。推論の後は同じ戻しをまた採る（推論の回数が 1 でも、モデルが求め直した切り方を戻すため）。
Consequences: 改行の直し（server の文脈を `\n` でも切る）と合わせて、修正前と同じ入力を 1 打鍵ずつ比べた（4 通りの左文脈。辞書の漢字 2 字の語 613、文 125、カタカナの語幹に送り仮名が付く文 27、カタカナ語の多い文 36）。先頭が変わったのは、漢字語 2452 件中 218 件（正しい表記になった 179、ならなくなった 9、どちらでもない 30）、文 500 件中 1 件（歌うまい → 歌上手い）、語幹の文 108 件中 4 件（ドツボにハマる → ドツボにはまる）、カタカナ語の文 144 件中 0 件。悪くなる 9 件は、戻した後の引き直しで表記や区切りが変わるもの（「折合」→「折れ合い」「土淵」→「土ぶち」「西沢」→「西澤」）。1 打鍵の平均時間の増加は 0.5 ミリ秒以内（2 回目の計測のカタカナ語の文だけ 1.4 ミリ秒）で、推論の回数は増やしていない。読み全体をカタカナにする選択（「ハラタ」）と、漢字どうしの切り直し（「軽具」）は残る。本家を取り込むときは、この違いを残すか確かめる。

## ADR-042: 学習の保存・消去の失敗を呼び出し側へ返す（本家と違う挙動）
Status: accepted (2026-12-16)
Context: 本家は学習の保存・忘却・消去の失敗を debug 出力にだけ書く。server では失敗がログに残らず、消去に失敗しても成功を返していた。
Decision: `LearningManager`・`DicdataStoreState`・`KanaKanjiConverter` の保存・忘却・消去を `Result` にする。`save` は、保存するものが無ければ `Ok(false)`、保存できたら `Ok(true)`。失敗したときの一時記憶・キャッシュ・壊れ状態の扱いは変えない。学習のフォルダーやファイルが無いときの消去は成功にする。
Consequences: server は失敗をログに残し、入力履歴の消去の失敗を gRPC のエラーで返す。anco の保存は失敗を `failed to save` と出す。本家を取り込むときは、この違いを残す。

## ADR-043: 保存前の学習語を、1 字ずつの入力でも引く（本家と違う挙動）
Status: accepted (2026-12-16)
Context: 本家（`DicdataStore.swift` の `minCount < $0.key + 1`）は、一時記憶の深さ（0 始まり）を字数より 1 小さいまま比べる。前の打鍵のラティスを引き継ぐ 1 字ずつの入力では、今回足した字で終わる学習語が落ち、ファイルに保存するまで候補に出なかった。
Decision: `minCount <= key + 1` にする。動的ユーザー辞書の語は key が字数で、同じ式のままでも落ちないので分けない。
Consequences: 学習して保存する前の語が、1 字ずつの入力でも候補に出る。一時記憶が空のときの結果は変わらない。

## ADR-044: 予測の確かめの出力は、標準出力に出さない（本家と違う挙動）
Status: accepted (2026-12-17)
Context: 本家（`KanaKanjiConverter.swift` の `print(fullClause.text, predictions)`）は、変換のたびに入力中の本文と予測候補を標準出力に書く。移植版は記録に合わせて同じ行を出していたが、エンジンは server に組み込むので、入力した文字が出力に残る。
Decision: debug feature のときだけ出す。この行を含んでいた記録 11 件（`trap-005`・`006`・`015`・`019`・`069`・`071`・`072`・`073`・`212`・`213`・`214`）は、その行を手で消した。まだ追跡（digest）していた `trap-015`・`019`・`071` は、ADR-010 のケースと同じく `rust-anything.cases.json` から外した。
Consequences: `anco run` の出力は、本家よりこの 1 行だけ少ない。この 11 件を録り直すと行が戻るので、録り直さない。

## ADR-045: 配布する辞書に JMnedict の人名を足す
Status: accepted (2026-12-17)
Context: Mozc と azooKey の辞書には近年の下の名前（陽葵=ひまり・悠翔=はると・心菜=ここな など）がその読みでは無く、候補に出なかった。
Decision: JMnedict の苗字と下の名前のうち、Mozc に無いものを `data/names.tsv`（`scripts/names.ts`）にし、近年の名前の一部は `data/names-extra.tsv` に手で足す。品詞は Mozc の「人名,名」「人名,姓」にして、敬称や姓と名の接続を使う。点数は Mozc の人名の多くより低い固定値（コスト 8300、同じ読みの中は 5 ずつ下げる。足した行には Mozc だけの語の -1 点がかからないので、Mozc の表でのコスト 7800 ほどに並ぶ）にする。
Consequences: これまで出ていた人名の順位は大きくは変わらず、無かった名前は後ろのほうの候補に出る。JMnedict には使われる回数が無いので、よくある名前でも先頭にはならないことがある（選べば学習する）。Mozc の人名のうちコスト 7800 より後ろのもの（名の約 9%・姓の約 22%）は、足した名前に抜かれることがある。助詞などと同じ読みの名前（ので=埜手、では=出羽）や珍しい苗字も入るので、意味の通らない入力では先頭の候補が名前に変わることがある（試した 9053 件中 6 件）。JMnedict のデータは CC BY-SA 4.0。

## ADR-046: 入力中の予測の語を、深さだけで絞った枝全体から引く（本家に無い）
Status: accepted (2026-12-17)
Context: 本家の予測（`get_prediction_louds_dicdata`）は、1 字の読みでは 3 字先まで・深さ優先で 700 ノードまでで打ち切る。「げ」では先に「ゲー…」の枝で数を使い切り、「げん…」の語（現在・限定）に届かない。長さの罰と件数の絞り込みもあり、よく使う語が予測に出なかった。
Decision: server の予測候補のために `request_word_predictions` を足す。打った読みの枝を深さだけで絞って（1 字は 3 字先、2 字以上は 5 字先まで）全部見て、読みが打った読みより長く `prediction_usable` の語を、語の点 + 文頭からの接続の順に並べる。末尾の打ちかけのローマ字は、続きうるかなに広げる。標準の辞書の上位 32 語は読みごとに覚える（最大 1024）。ユーザー辞書と学習の記憶は同じ深さで毎回引く。本家と同じ `main_results`・`prediction_results` は変えない。
Consequences: 1 字の読みの初回は辞書を広く読むので時間がかかる（release で中央 3ms・最大 30ms ほど）。server は起動後に 1 字の読みを引いて覚えさせる。覚えた読みは 0.02ms ほど。

## ADR-047: 「〜にしよう」「〜としよう」は、点数ではなく並びを直して「しよう」を先頭にする
Status: accepted (2026-12-17)
Context: 「構成にしよう」が「構成に使用」になる。サ変名詞の「使用」は、辞書でも Zenzai でも、意向の「し＋よう」より強い。辞書の接続に点数を足す案は、Zenzai（既定）では先頭が変わらず、左の単語を Zenzai にも渡しても変わらなかった。
Decision: 読みが助詞（に・と）と「しよう」（後ろは「か」「ね」「よ」・句読点まで）で終わり、先頭の候補が使用・仕様・試用・私用なら、同じ語の「しよう」の候補を先頭へ移す（`server` の `engine/volitional.rs`）。読みが「しよう」だけのときは、左の文章の終わりの助詞を見る。助詞と名詞を続けて覚えた候補（「電源に使用」を選んだ後）は動かさない。名詞だけを覚えた候補は動かす（覚えた「使用」はどの文にも含まれうるため）。左の文章の終わりは、直前に確定した単語があればそれを、無ければアプリから受け取った文章を見る。「で」「を」は「で使用」「を使用」をよく打つので含めない。
Consequences: 文末の「電源に使用」は 2 番目以降になる。左の文章を渡さないアプリでは、助詞までを確定してから打った「しよう」は「使用」のまま。

## ADR-048: 辞書が 1 語としている読みを、Zenzai が分けた表記を先頭にしない
Status: superseded by ADR-068 (2026-12-17)
Context: Zenzai は先頭の字から表記を決めるので、辞書に 1 語で入っている読みを別の語に分けた候補（「みしてい」の「見四手井」、文の中の「不逮捕」が「不退補」、「裸一貫」が「は高一貫」）を先頭にすることがある。server の推論の回数（1）を 2・3・5 に増やしても、1 字ずつ打つ入力では 240 問中 1〜2 問しか直らなかった。
Decision: Zenzai の先頭の候補と辞書だけの変換（`add_alternatives`）の先頭を、読みの切れ目がそろう区間ごとに比べる。辞書が漢字を含む 1 語で Zenzai が 2 語以上の、読み 3 字以上の区間は、辞書の語に置き換えて先頭にする。打ちかけのローマ字が残る打鍵では、直前の辞書の結果を使う（`server` の `engine/dictionary_words.rs`）。元の候補は次に残す。学習で覚えただけで、内蔵辞書にもユーザー辞書にも無い表記は使わない。3 字は、助詞の分け方に触れないように決めた（下の 240 問では 2〜4 字で結果が同じ）。
Consequences: `crates/server/tests/quality.rs`（AJIMEE-Bench 200 問と日常の文 40 問、学習なし）を 1 字ずつ打つと、12 問の先頭が変わり、5 問が正解になって、悪くなった問題は無い。問題を見たうえで作った規則なので、この数字は甘い。規則を決めたあとに書いた文 30 件と短い言い回し 50 件では、それぞれ 1 件が変わって良くなった。Mozc の語の読み 1000 件を単独で打つと 216 件が変わった。抜き出した 60 件を目で分けると、良くなった約 38、どちらともいえない約 19、悪くなった 3（阻害液 → 曽我井駅、軽い肩 → 軽い方、待ちした → 町下）。辞書から抜いた読みなので規則に有利で、多くは固有名詞。以前に覚えた「見シテイ」のような表記は、「未指定」を一度選ぶまで先頭に残る。

## ADR-049: 同梱モデルを zenz-v3.2-small に替える
Status: superseded by ADR-068 (2026-12-18)
Context: `crates/server/tests/quality.rs` で 1 字ずつ打つと、zenz-v3.5-xsmall は AJIMEE-Bench 200 問の正解が 155 で、外れた 45 問のうちモデル単体の貪欲デコードで正解できたのは 3 問だけだった。変換側の規則では大きく伸びない。
Decision: 本人の判断で、同梱モデルを `zenz-v3.2-small-gguf` の `ggml-model-Q5_K_M.gguf`（CC BY-SA 4.0、約 74 MB、リビジョン `ef3e66e`）に替える。GPT-2 の構造なので、読み替えは ADR-030 の語彙の上書きだけで足りる。
Consequences: 同じ測り方で、AJIMEE-Bench の正解は 168、日常の文 40 問は 92.5% から 95% になった。240 問では 19 問が正解になり、5 問が悪くなった（専攻 → 先行、事典 → 時点など）。インストーラーは約 32 MB 大きくなる（モデルのファイルは約 15 MB の増加だが、v3.5-xsmall ほど圧縮が効かない）。変換は遅くなる。続けて測った 1 回では、打鍵ごとの時間が中央値 29 ms → 65 ms、95 パーセンタイル 150 ms → 348 ms だった（ほかの処理も動く PC で、値はばらつく）。実機の体感は未確認。`third_party/llama-cpp-sys-2` の `zenz-hc4` の移植は、同梱モデルでは使わなくなる。v3.5 に戻せるように残していて、外すかは決めていない。

## ADR-050: 打鍵ごとの推論のスレッド数は、最大 4 にする
Status: accepted (2026-12-18)
Context: 推論のスレッド数は、論理 CPU 数 − 2 を 1〜8 に収めていた（本家と同じ。8 スレッドの PC）。ほかのアプリが CPU を使っていると、スレッドを増やすほど待ち合わせが長くなる。日常の文 40 問を 1 字ずつ打つ 573 打鍵で、8 個の負荷プロセスをかけて測ると、1 打鍵の平均は 8 スレッドで約 800〜850 ms（p95 は約 3.7〜4.6 秒）、6 スレッドで約 200 ms、4 スレッドで約 36 ms、2 スレッドで約 46 ms だった。空いた状態では 4・6・8 スレッドがほぼ同じ（2 回目の p50 は 8 で 21 ms、6 で 19 ms、4 で 20 ms、2 で 28 ms）。
Decision: 本人の判断で、Windows では打鍵ごとの推論のスレッド数を最大 4 にする。`select_inference_thread_count`（本家の移植）は変えず、`inference_thread_count` で上限をかける。
Consequences: 変換結果は変わらない（40 問の最終結果のハッシュが 2・4・6・8 スレッドすべてで一致）。空いた状態の速さは 8 スレッドとほぼ同じ。論理 CPU が 5 以下の PC（もともと 4 以下）には影響しない。6 以上の PC は 4 になる。測ったのは 1 台（Ryzen 5 7640HS、6 コア 12 スレッド）だけなので、ほかの CPU は未確認。

## ADR-051: ローマ字の打ちかけが残る打鍵は、推論せず前の打鍵の先頭の候補を引き継ぐ（本家と違う挙動）
Status: accepted (2026-12-20)
Context: 確定せずに長く打つと、子音だけを打った打鍵（読みの末尾に `k` などが残る）が 1 打鍵ごとに重い。この打鍵の入力は次の 1 打鍵でかなに置き換わるので、モデルの評価は引き継げず、推論が丸ごと無駄になる。本家は打ちかけの間の評価を省くが（`request_rich_candidates` が false のときだけ）、server は別の候補（rich）を求めるので省けない。server だけで rich を false にする案は採らない。推論の回数が 1 だと、推論で直された打鍵の後に評価済みの候補が残らず、続く打ちかけの打鍵で省くと、次のかなの確定で先頭の制約が空になり、Zenzai が選んだ先頭が辞書の選択へ戻る。
Decision: `ZenzaiMode::defer_pending_input`（既定は false。`off`・`on` も false）が立っていて、個人化が無く、前のキャッシュがあり、次の 3 つがそろう打鍵だけ、`all_zenzai` はモデルを呼ばない（`Kana2Kanji::all_zenzai_for_pending_input`）。(a) カーソルまでの読みの末尾にローマ字の打ちかけが残る（`dropped_suffix_count > 0`）。(b) 打ちかけを除いた読みが、前のキャッシュを作った入力の読みと同じ（`ZenzaiCache::continues_with_pending_input`）。「ん」が確定する打鍵（`n` の次の子音）、「っ」が確定する打鍵（子音の重ね）、部分確定や削除の直後などは読みが違うので、今までどおり推論する。(c) 制約を満たす辞書の下書きがある。省く打鍵は、(1) 前のキャッシュの先頭の候補から、読みの先頭に合う語を最後の語も含めて集め（`ZenzaiCache::get_display_constraint`。無ければ前の制約。最後に先頭の候補の固定）、(2) それを制約にした辞書の下書きを 1 回だけ作り、最良の 1 件を結果にする。(3) キャッシュは前の打鍵のものをそのまま返す（`for_pending_input`）。(b) があるので、このキャッシュは直前に推論した打鍵のものと読みが同じで、次の打鍵が、かなを 1 字ずつ打った場合と同じ入力を見る。KuzuKey の server は、打鍵ごとの変換（`Engine::convert`）にだけこのフラグを立てる。Space や文節の操作など、利用者が明示的に変換する経路（`sentence_options`・`convert_apart`・`convert_whole` など）は立てず、末尾が打ちかけでも推論する。`request_rich_candidates` は true のまま。あわせて、候補が英字や読みのままのカタカナの語を最後の語にだけ持つときは、ADR-034・041 の制約なしの変換を作らない（最後の語は比べる相手の語の終わりより先に終われないので結果は同じ。`word_split_by_model` の試験で確かめた）。推論の回数は `Zenz::evaluation_count`（thread ごと。試験用）で数える。
Consequences: 省く打鍵の候補一覧から、Zenzai の別候補（rich の分）が消える。先頭は「前の推論の先頭の候補＋打ちかけの英字」になる。省いた打鍵の次にかなが確定する打鍵は、推論した打鍵と読みが同じ入力から続くので、かなを 1 字ずつ打った場合（`quality.rs` の typed、AJIMEE の測り方）と同じ制約を引き継ぐ。ただし、省く条件に合わず推論した打ちかけの打鍵（「てんk」など）の後は、その打鍵が打ちかけを含む読みで評価されるので、次の打鍵はそのキャッシュから続く（今までと同じ）。フラグが立っていなければ何も変わらず、Zenzai なしは記録と厳密一致する（ADR-017）。本家を取り込むときは、この分岐を残すか確かめる。

## ADR-052: 使わなくなった学習のシャードは、保存とは別に server が消す（本家と違う挙動）
Status: accepted (2026-12-24)
Context: 本家は学習を書き出すとき、新しいシャードだけを上書きする。忘却や期限切れでシャードが減ると、後ろの `memory{N}.loudstxt3` と `.2` が残り、忘れたはずの語がファイルに残り続ける。保存の中で消すと、Swift の記録（golden の `pause-extra-shard-temp`）と合わなくなる。
Decision: 保存の形式と保存の処理は本家のままにし、後始末を `KanaKanjiConverter::remove_stale_learning_files` として分ける。呼ぶのは KuzuKey の server だけ。`.pause` が無いときに、`memory.memorymetadata` の件数からシャード数を求め、それ以上の番号の `memory{N}.loudstxt3` と `.2` があり、全シャードの件数が合う場合だけ、それらを消す。番号は数字の表記まで一致するものに限る。あわせて、書き出しの途中で止まって残った一時ファイル（`memory….<pid>.<連番>.tmp`。忘れた語を含みうる）を、`.pause` が無ければ件数を確かめずに消す（どの処理も読まない）。消去（`reset`）でも消す。
Consequences: 引くときも次のマージもシャード数より後ろは読まないので、変換の結果は変わらない。件数を確かめられないときはシャードを消さず、次に呼んだときに改めて確かめる。本家を取り込むときは、この関数を残す。

## ADR-053: 学習した語の点は、同じ読みを学習語なしで変換した経路を基準に抑える（本家と違う挙動）
Status: accepted (2026-12-25)
Context: ADR-037 の 4.0 は語の長さや品詞のつながりによらず足すので、覚えた 1 語が、その読みを含むだけの別の文の区切りまで変えた（「むりしなくてもいい」→「無利子なくても良い」、「せつびのみ」→「設備の身」）。特定の語を名指しして直さず、全部の語に同じ式を当てる。
Decision: (1) 学習語（読み R、n 字）の点は、`min(元の点 + learned, S* - 文頭からの接続 - 文末への接続 + 0.5 + 0.5*n + g)`。S* は R だけを文頭から文末まで変換した最良の経路の点、g は回数と新しさの点（`元の点 + 4 + 4/n`、0〜3）。S* は辞書・ユーザー辞書と、R より短い学習語で作り、R と同じ長さの学習語は使わない。文節をつないで覚えた語も同じ式で、左の語をまたぐ語（ADR-038）も同じ値になる。S* が作れない読みは上限を付けない。1 度だけのカタカナ（ADR-040）は `min(元の点, 上限を付けた点 - learned)`（上限に当たっても、ほかの学習語より `learned` の分だけ低い）。上限で点が `scoring.json` の閾値を下回っても、学習語は候補から落とさない。(2) 同じ読みの学習語どうしは、上限に当たると g の順になる。(3) 変換する読み全体が学習語 1 つのときは、文末の点に `learned + 1.0*n` を足し、覚えた表記を先頭にする。語の点には入れないので、次の 1 字を足した変換には残らない。(4) 文の終わりの文節の予測には、読みがちょうど同じ学習語を出さない（上限の無い点で文の変換より上に来るため）。変換する読み全体が学習語と同じなら、これまでどおり出す（文末や選び直しの加点に負けないよう、まだ保存していない学習語を文の変換より上に置く。保存した後は、回数と新しさの点の順か、Zenzai ならモデルの選び方に従う）。長い読みの予測は今までどおり `learned` を足す。(5) S* は読みごとに覚え（最大 4096）、学習、ユーザー辞書、キーボードの言語、`weak_one_off_katakana` が変わったら捨てる。(6) `learned` が 0 の辞書（本家の辞書）では何もしない。学習の保存形式と `scoring.json` の形式は変えず、係数は `dicdata_store.rs` の定数にする。Zenzai の学習語の優先は変えない。(7) 上限だけでは、文の中で選び直した表記（「下りる」「箸で」）も次に出なくなるので、変換が決まった後に、最良の候補の区切りを保ったまま表記を選び直す（`DicdataStore::respell`）。最良の候補の連続する単語と、範囲と読みがちょうど同じ学習語を候補に加え、学習語には覆う単語 1 つごとに `learned` を足し、単語のつながりの点は変換と同じものを使って、並びの上だけで最良を選ぶ。1 語を 1 語に替えるときは自立語・付属語・接頭語の別が、複数の単語に関わるときは両端の品詞の大分類が同じものに限る。1 度だけのカタカナ（ADR-040）は使わない。足した点は区切りの違う候補との比較に使わない。Zenzai では、モデルに見せる前の下書きごとに選び直し、制約は制約つきの変換と同じ決まりで守る（学習語は制約の外でも使うが、その後ろに辞書の語は続けない。守らないと、断られた学習語が下書きに戻り続けて推論の回数を使い切る）。モデルが学習語を断った後は選び直さない。
Consequences: 覚えた語を含むだけの文は、学習なしと同じ区切りになりやすい。同じ区切りの中の表記は、覚えたものに替わりやすい（同音語も、つながりの点の差が小さければ替わる）。区切りの違う候補を文の中で選んでも、次に先頭へ出るとは限らない。学習語を含む読みを初めて変換するときは、その読みを調べる変換が増える。

## ADR-054: 読めない学習ファイルは無いものとせず、保存を失敗させる（本家と違う挙動）
Status: accepted (2026-12-26)
Context: 本家（`try?`）は `memory.memorymetadata` とシャードの読み取りの失敗を、すべて「学習が無い」と扱う。バックアップやウイルス対策が掴んでいるだけでも、続く書き出しが長期の学習を消した。
Decision: ファイルが無い（`NotFound`）ときだけ、これまでどおり空として扱い、ほかの I/O エラーは `LearningMemoryError::Io` で返す（ADR-042 で呼び出し側に届く）。読めた中身が壊れているときの扱いは変えない。
Consequences: 読めない間の保存と忘却は失敗し、ファイルと一時記憶は残る。server は次の保存でやり直す。消去（`reset`）も、1 つ消せなくても残りを消してから、最初の失敗を返す。本家を取り込むときは、この違いを残す。文字表（`louds/charID.chid`）が空のときも、学習を全部捨てて書き出すことになるので失敗させる。消去は `.pause` を最初に消し、消せなければほかも消さずに失敗を返す（`.pause` だけ残して `.2` を消すと、復旧と保存が失敗し続ける）。保存が `.pause` を作った後に失敗したときは、書く内容が `.2` にそろっているので一時記憶を空にする（残すと復旧の後に同じ分をもう一度数える）。次の保存は、新しい学習が無くても復旧する。

## ADR-055: Zenzai の 2 系列は KV を統一し、推論の失敗の後は記録を KV に合わせる（本家と違う挙動）
Status: accepted (2026-12-26)
Context: `n_seq_max = 2` で `kv_unified` が既定の false だと、1 系列は `n_ctx / 2` = 256 トークンになり、元の 512 より長い入力でだけ推論が失敗して、辞書の下書きがそのまま出た。また本家は decode に失敗しても前回の入力の記録を書き換えないので、切り詰めた KV とずれ、次の推論も失敗しうる。
Decision: `kv_unified = true` にする。KV の総量は変わらない。decode に失敗したら、記録を KV に残した先頭の部分にする。
Consequences: 1 系列で 512 トークンまで推論できる。超える長さは元と同じく失敗する。本家や llama.cpp を取り込むときは、この指定を残す。

## ADR-056: 不正な date・random テンプレートは、展開せず文字のまま返す（本家と違う挙動）
Status: accepted (2026-12-26)
Context: 本家は暦・言語・型が不明なタグや、乱数の範囲にできない値で停止する。ユーザー辞書に登録できるので、その読みを打つたびに変換が失敗した。
Decision: `DateTemplateLiteral::import` と `RandomTemplateLiteral::import` を `Option` にし、本家が停止する値（ずらす秒数の桁あふれを含む）は `None` にする。候補の展開はそのタグを飛ばし、`TemplateData::new` は不明なテンプレートと同じく例の日付にする。
Consequences: 正しいテンプレートの結果は変わらない。整数として読めない値を 0 にするなど、本家が停止しない扱いはそのまま。ずらした後の時刻が時間帯の扱える範囲を超えるときは、近い端の UTC との差を使う。

## ADR-057: モデルが候補を断ったら、制約を満たす候補のうち点の最も高いものを代わりにする（本家と違う挙動）
Status: accepted (2026-12-27)
Context: 本家は、断られた候補の代わりに、候補の並びで制約を満たす最初のものを使う。並びは点の順ではないので、点の低い語の並びが選ばれる。本家は続けて推論して直すが、server は打鍵ごとの推論が 1 回なので、代わりの候補がそのまま表示される（「塞いで」が「負佐出」、「3番目」が「3晩目」、「あおいで」が「あ甥で」）。
Decision: `all_zenzai` の `review_new_constraint` の 2 か所で、制約を満たす候補のうち `value` の最も高いものを選ぶ（`Kana2Kanji::retry_candidate`）。同点は並びの先のもの。推論の回数は変えない。
Consequences: 代わりの候補は、制約の中で辞書と学習の点が最も高いものになるので、誤って覚えた句が選ばれることもある（「消えないように」が「消え内容に」）。それは ADR-058 で抑える。Zenzai なしは変わらない。本家を取り込むときは、この違いを残す。

## ADR-058: 学習なしでも同じ表記になる語は、ほかの表記を覚えていなければ加点を半分にする（ADR-053 の上限の変更）
Status: accepted (2026-12-27)
Context: ADR-053 の上限は、選び直していない語にも `0.5 + 0.5*n + g` を足す。「ないように」を「内容に」と確定しただけで、「落ちないようにして」が「オチ内容にして」になり、そのまま確定すると誤った句も覚えて残る。
Decision: S* の経路の表記が学習語と同じで、同じ読みのほかの表記を覚えていなければ、足す分を半分にする。ほかの表記も覚えていれば、選び分けているので今までどおり足す。`reading_value` は点と一緒に表記を返す。
Alternatives: 足さない（0）と、文の中の 1 文節だけを選び直して同じ文を打ち直したときに選んだ表記が出る数（Zenzai あり、390 件）が 327 から 309 に減る。半分なら 318。別の文の正解を崩した数は、0 でも半分でも 7 と 4 で同じ（減らさないと 8 と 4）。回数と新しさの分（`g`）だけを除く案と、辞書に無いつないだ句だけを減らす案は、上の「オチ内容にして」を防げない。
Consequences: もともと先頭に出る表記を確定しても、ほかの文の区切りが変わりにくい。文の中で選び直した表記が、単独の読みではもともと先頭になるもので、ほかの表記を覚えていなければ、文の中で先頭に出にくくなる（上の 9 件）。

## ADR-059: 時計が記録より過去のときは、学習の日付と回数を変えない（本家と違う挙動）
Status: accepted (2026-12-28)
Context: 本家は、最後に使った日が今日より後の項目を「今日・回数 1」に置き換える。時計が一時的に過去へ戻った間に保存すると全項目がそうなり、時計が直った後に 128 日の期限で全部消える。
Decision: 保存と忘却の書き直しで、`today < last_used_day || today < last_updated_day` の項目は日付と回数を変えず、期限の判定と半減を飛ばす。
Consequences: 時計が戻っている間に新しく覚えた語は戻った日付で保存するので、時計が直った後は本家と同じく期限と半減の対象になる。golden の `memory.json` は `clock-backwards` の op 5 以降だけが食い違う。本家を取り込むときは、この違いを残す。

## ADR-060: 本家が停止する日付と語数は、停止せずに扱う（本家と違う挙動）
Status: accepted (2026-12-28)
Context: 本家は、今日が `UInt16` の範囲外（2022-01-08 より前、2149-06-07 以降）の時計と、1 つの読みに 256 語以上ある学習の書き出しで停止する。後者は以後の保存と忘却も失敗し続ける。
Decision: `LearningManager::today` は `Option` を返す。`None` のときは何も覚えず、保存・忘却・復旧は ADR-059 と同じく期限の判定と半減をしないで続ける。1 つの読みで保存する語は、最後に使った日が新しく回数が多い順に 255 語まで（並びは元のまま）。
Consequences: 255 語以下の出力は変わらない。本家を取り込むときは、この違いを残す。

## ADR-061: 学習・ユーザー辞書の LOUDS は、形が合わなければ無いものとする（ADR-054 の一部変更。本家と違う挙動）
Status: accepted (2026-12-28)
Context: 切り詰められた `memory.louds` などは範囲外を読み、毎回 panic して変換も保存もできなかった。
Decision: `memory`・`user`・`user_shortcuts` の LOUDS は、`loudschars2` のバイト数を N として、N が 2 以上、ワード数が `(2N-1).div_ceil(64)`、0 の総数が N のときだけ読み、ほかは無いものとする（ADR-054 の「読めた中身が壊れているときの扱いは変えない」から外す）。`Louds::check_user_files` は、この「形が合わない」を、ファイルが無いことと読み取りの失敗から分けて返す。同じ理由で、品詞や意味の ID が点の表の範囲外の行は捨てる。標準の辞書の LOUDS は調べない。あわせて、読み取りに失敗したファイル（無い場合を除く）は「無い」と覚えず、次に読み直す。
Consequences: 次の保存が学習のファイルを書き直す。`trap.rs` の「同じ入力で同じく停止」は変えない。本家を取り込むときは、この違いを残す。

## ADR-062: 読み取りの失敗の間に作った値は覚えず、起動時に読めなかったファイルはあとで読み直す（本家に無い）
Status: accepted (2026-12-28)
Context: 辞書をほかのプロセスが掴んでいる間の欠けた値が、経路の点（ADR-053）・左の文・予測・ラティス・Zenzai のメモに残り、離された後も使われた。`charID.chid`・`mm.binary`・`scoring.json`・`affinity.bin` を起動時に 0.2 秒より長く掴まれると、再起動まで空か本家の点数のままだった。
Decision: 無い（`NotFound`）・中身が違う（`InvalidData`）以外の読み取りの失敗をスレッドごとに数え、値を作る前後で数が違えば覚えない（変換の途中結果は捨てる）。起動時に失敗で読めなかったファイルは、変換と予測の呼び出しの初めに待たずに 1 回読み直し、失敗したら 5 秒空ける。読めたら置き換え、それから作った値を捨てる。
Consequences: 失敗の無い変換は、数の比較が増えるだけ。失敗が続く間は、打鍵ごとに初めから変換する。1 回の変換の間は、読めなかったファイルを開き直さない（失敗はその度に数える）。相性の表は開いてから読み終えるまでの失敗を数える。絵文字辞書は、引くときに同じ間隔で読み直す。ユーザー辞書の分け方（`split_user_dictionary_entries`）は、server が `KanaKanjiConverter::retry_unread_files` で文字表を使えると確かめてから分け直す。

## ADR-063: LOUDS は、検索が範囲の中で終わる木のときだけ読む（ADR-061 の一部変更。本家と違う挙動）
Status: accepted (2026-12-28)
Context: ADR-061 の検査（ワード数と 0 の総数）は、ビットの並びだけが壊れたファイルを通し、検索で panic した。
Decision: 読み込み時に 1 回走査し、先頭が `10`、N 未満の `z` 個目の 0 の所で 1 が `z` 個以上、N 個目の 0 の所で 1 がちょうど N-1 個であることを確かめる。学習・ユーザー辞書に加え、標準の辞書にも掛ける。1 が 64 個以上先行している間はワード単位で数えるので、配布辞書 226 個（243 万節）で 0.2 ms、最も遅い形（50 万節の鎖）で 0.9 ms。
Consequences: 書き出した LOUDS はすべて通る。壊れたものは無いものとする。`loudschars2` の中身は検査しない（どの値でも範囲の中で引ける）。本家を取り込むときは、この違いを残す。

## ADR-064: 助詞などと読みが同じ数を含む学習の句は使わない（本家と違う挙動）
Status: accepted (2026-12-29)
Context: 「プリズム2設定しているのに」のまま一度確定すると、つないだ句「プリズム2」「2設定」も覚え、ほかの文の「に」まで「2」にした。ADR-053 の上限は、読みの長い句ほど緩む。
Decision: 長期記憶から引いた句のうち、「2（ニ）・3（サン）・4（シ）・5（ゴ）・9（ク）」の 1 桁の数で終わるもの（接頭詞か「第」と、英字に続くものを除く）と、その数で始まり左右の品詞がどちらも「数」のもの（文節の境目でつないだ句。「5万」などを除く）を、文の変換と予測で使わない（`DicdataStore::has_stray_number`）。標準の辞書かユーザー辞書に同じ読みと表記がある語（「中3」）は残す。新しく覚えないようにするのは server（`digits::strays`）。ファイルは書き換えない。
Consequences: 数だけの語、「2回」のように数える語が付く句、数字キーで打った数は変わらない。かなで打って「レベル5」を選んでも、覚えず、次に先頭には出ない。辞書で接尾の品詞を持たない語が続く数（「2段階」「3単位」）と「3対2」の「2」は、文の途中では覚えず、文頭でも「2」と「段階」を別々にだけ使う。数が途中にある全体の句（「プリズム2設定」）と、英字に続く数（「LINE2」。型番かもしれない）は、覚えていれば使い、かなに直して確定したときに server が忘れる。本家を取り込むときは、この違いを残す。

## ADR-065: 点数で大きく劣る不自然な区切りを、辞書の区切りに戻す（ADR-048 の拡張）
Status: superseded by ADR-068 (2026-12-29)
Context: 短い文節だけを打つと、Zenzai が「章で」を「生出」、「以外が」を「イガイガ」、「総点検して」を「総点検志手」、「デスクトップに」を「でスクトップに」にした。ADR-048 は、辞書が漢字を含む 1 語にしている所しか戻さない。
Decision: Zenzai と辞書だけの変換で読みの切れ目がそろい、語の分け方が違う区間のうち、語の点数の和が辞書より 5 を超えて低く、次のどれかに当たるものを辞書の語に戻す（`server` の `engine/dictionary_words.rs`）。(1) 辞書が普通の語にしている所を人名・地名などにしている（敬称の前を除く）。(2) 名詞と助詞を、助詞まで 1 語にしている（同じ助詞で終わる 1 語を除く）。(3) 読み 3 字以上の片仮名の 1 語を分けている。学習した語とユーザー辞書の語は変えない。
Consequences: 実際の入力 1000 件（前の文章なし・ありの 2 通り）では 12 件の先頭が変わり、11 件が正解になって、悪くなったものは無い（`extra-words.tsv` に足した 3 語の効果を含む）。この入力を見て決めた規則なので、数字は甘い。別に Mozc の辞書から選んだ名詞・姓・地名の 2080 件では、変わったのは 5 件で、悪くなったものは無い。条件を付けずに点数の差だけで戻すと、「地球讃歌」「語数」「跳ねて」などが壊れた。同じ区切りの同音語（「機能」と「昨日」）は変えない。

## ADR-066: 1 打鍵ずつの変換は、語の長さの上限を打鍵数とかなの数で別々に見る（本家と違う挙動）
Status: accepted (2026-12-31)
Context: ローマ字は打鍵数がかなの数より多い。`kana2lattice_changed` は、変わった部分に 20 打鍵では届かない位置も `lookup_dicdata` に渡し、`lookup_dicdata` は片方の範囲が無効だと、有効なもう片方も引かずに空を返す。このため、20 打鍵を超える読み（かなでは 20 字以内）の登録語・学習・辞書の語が、1 打鍵ずつ打つと候補から欠けた（一括の変換では出る）。
Decision: `kana2lattice_changed` で、届かない範囲を打鍵とかなで別々に除いてから渡す。Zenzai の `kana2lattice_all_with_prefix_constraint` は元からこの形。`lookup_dicdata` は共用なので変えない。
Consequences: 1 打鍵ずつの変換が一括の変換と同じ語を引く。本家を取り込むときは、この違いを残す。

## ADR-067: 助詞の取り違えと片仮名 1 字の切れ端も、辞書の区切りに戻す（ADR-048・065 の変更）
Status: superseded by ADR-068 (2027-01-01)
Context: ADR-048 の差し替えは、Zenzai の正しい「に」+「なっ」を辞書の「担っ」に変えた。逆に、入力の先頭の「文字」が「も」+「自」になり、「アーカイブ済みも」が「アーカイブズ」+「ミ」+「も」になるものは、ADR-065 の型に当たらず残った。
Decision: `server` の `engine/dictionary_words.rs` で次のようにする。(1) Zenzai の区間が格助詞で始まり、点数の和が辞書の 1 語より高いときは、辞書の語に差し替えない。(2) 入力の先頭が助詞「も・は・が・を」で、辞書が同じ所を漢字の語で始めるときは、左の文章が無いか点数の差が 4 を超えれば辞書の語に戻す。(3) 片仮名 1 字を切り出した区切りを、ADR-065 の不自然な型に加える。(4) Zenzai を使わない変換は左の文章を見ないので、`engine/volitional.rs` で、「を・が・は・も・で」の後でない「になっ〜」を「担っ〜」より前に出す。学習した語とユーザー辞書の語は、これまでどおり変えない。
Consequences: 品質測定の 649 件では、正解した件数が打鍵ごと・一括とも変わらない。「も自作した」「も自作者」は、辞書の区切りのほうが点数が低いので変わらない。
## ADR-068: モデルを Mitsume v1 に替え、文を丸ごと変換する（ADR-049 の置き換え、本家と違う挙動）
Status: accepted (2027-01-01)
Context: zenz は表記を 1 字ずつ決めるので、読みを取り違えたり語を途中で切ったりし、辞書の区切りへ戻す規則（ADR-041・048・065・067）が増え続けた。AJIMEE-Bench v2 の 628 問をエンジン単体で測ると（G15、左の文章あり、以下同じ）、zenz-v3.2-small は正解 71.5%・中央値 128.0 ms だった。Mitsume v1（Apache-2.0）は自分の辞書から語を選ぶので読みが変わらず、nano は 75.0%・15.4 ms、medium は 83.6%・79.4 ms だった。
Decision: (1) モデルを `zenzai::SentenceModel` として外から受け取る（`ZenzaiMode::sentence_model`。無ければ今までどおり zenz）。返った文は、表記の全体を制約にして（`PrefixConstraint::whole_text`。学習とユーザー辞書の語にも掛ける）ラティスの語の列に直し、ラティスに無い語は低い点数（-12）で足す。学習・候補一覧・文節の編集は今までの仕組みのまま働く。(2) server は nano で変換し、1 位と 2 位の点差が小さいときだけ medium で変換し直す。点差は、利用者が明示的に求めた変換（`inference_limit > 1`）で 2.0、打鍵ごとの変換で 1.0。打鍵ごとの変換では medium の逆向きの計算を省く。(3) 重みは、読み込むときに 8 bit にする。(4) 登録した語と学習した語は、モデルの辞書に足して点を上乗せする。学習した語は、読み 3 字以上で、それなしで変換した文の語の切れ目に合うものだけを使う。(5) ADR-048・065・067 の規則（`server` の `engine/dictionary_words.rs`）は消す。ADR-041・057 は zenz を使うときだけ働き、ADR-051 はどちらでも働く。(6) 推論のスレッド数は Mitsume の既定（論理 CPU 数の半分、2〜8）にする。ADR-050 の上限 4 は zenz を使うときだけ掛かる。(7) medium は裏で読み込み、5 分間変換しなければ手放す。(8) 本人の判断で、モデルは同梱せず、ニューラル変換を有効にしたときに server が Hugging Face から取得する（ADR-030 の同梱をやめる）。
Consequences: 二段方式は AJIMEE-Bench v2 で 82.8%・中央値 27.6 ms（p95 336.5 ms）。KuzuKey に組み込んだ品質測定の 649 問では、正解は再変換で 522 問から 547 問、打鍵ごとで 522 問から 533 問になった。時間（中央値・p95）は、再変換が 97・367 ms から 84・341 ms、打鍵ごとが 29・107 ms から 17・95 ms になった。左の文章のある文ほど良くなり、会話の文の打鍵ごとの変換は 211 問から 207 問に減った。打鍵ごとに nano だけを使うと 516 問で、前より悪くなる。medium の逆向きの計算を省かないと 542 問だが、p95 が 211 ms になる。カーソルの右の文章は、モデルが受け取れないので使わなくなる。取得する量は約 626 MB で、終わるまでは辞書だけで変換する。メモリは nano が約 70 MB、medium が約 470 MB。CPU が混んでいるときの速さ（ADR-050 の条件）は測っていない。
## ADR-069: 左に文章がある短い読みでは、medium を使う範囲を広げる（ADR-068 の変更）
Status: accepted (2027-01-02)
Context: MCK-Bench（同音語の選び分け。931 文・400 組）の外れは、ほとんどが正解を候補に持ちながらの選び間違いで、nano の点差が 2.0 以上でも medium のほうが正しいことが多かった。medium のエンジンの重みの調整では 1 点ほどしか上がらず、別の言語モデル（genmai-310M）で上位 5 候補を選び直すと 2〜4 点上がるが、1 回に 400 ms 以上かかる。
Decision: `server` の `sentence_model.rs` で、左の文章があり、読みが 16 字以下のとき、(1) 利用者が明示的に求めた変換は、nano を通さず medium で変換する。(2) 打鍵ごとの変換は、medium に切り替える点差を 1.0 から 2.5 に広げる。広げた範囲では、medium の点差が 0.5 未満で、nano の英字が medium で減るときだけ nano の結果を残す。逆向きの計算を省いた medium は「LANケーブル」を「ランケーブル」にするような僅差の取り違えをするため。僅差をすべて nano に戻すと、「お茶は熱い」「問題に解答する」のように medium が正しいときまで外す。打鍵ごとの変換で逆向きの計算もすると MCK-Bench はさらに 1〜2 点上がるが、p95 が zenz の 48 ms から 76〜99 ms に延びるので採らない。条件は MCK-Bench の半分の組と別の文で決め、残りの半分で確かめた。
Consequences: MCK-Bench（G15）は、再変換で組 71.5%・文 86.9% から 79.2%・90.4%、打鍵ごとで 65.2%・84.1% から 71.0%・86.3% になった。文の正解率は、条件を決めるのに使わなかった半分では、再変換が 89.6%、打鍵ごとが 85.4%。時間（中央値・p95）は、104 文を G15 が空いているときに同じ順番で測ると、打鍵ごとが 14・49 ms（zenz は 22・48 ms）、再変換が 46・154 ms（zenz は 23・99 ms）で、再変換は zenz より遅い。AJIMEE-Bench の左の文章がある 100 問は正解 93 問のままで、再変換の中央値は 114 ms（zenz は 113 ms）。上限を 24 字にすると MCK-Bench は 80.5%・91.0% になるが、この 100 問の中央値が約 140 ms に延びる。左の文章が無い変換は変わらない。
## ADR-070: 経路の探索を点数の上限で打ち切り、再変換の辞書変換をモデルの推論と並行に行う（本家と違う構成）
Status: accepted (2027-01-02)
Context: 再変換 1 回につき、モデルの推論の後に辞書だけの変換を 2 回（上位 10 件と 20 件）直列に行っていて、G15 ではその 2 回が nano の推論より長かった。時間の多くは、語の相性の表をすべての経路について引くことだった。
Decision: (1) `kana2lattice_all` は、語から次の語へ経路を配る代わりに、次の語ごとに届いた経路を集めて選ぶ（`core/arrivals.rs`）。相性の加点の上限を足しても残っている最下位に届かない経路は調べない。同点は届いた順で決め、前と同じ結果にする。差分の変換が使う `update_next_nodes` にも同じ打ち切りを入れる。(2) `request_candidates_beside` で、モデルの推論を別のスレッドで動かし、その間に辞書だけの変換を行う。(3) `search_together` で、2 つの辞書変換の単語引きを済ませてから、経路の探索を 2 つのスレッドで行う。条件（入力・件数・左の文章）が合わない結果は使わず、スレッドを作れないときは順番に計算する。
Consequences: G15 の AJIMEE-Bench v2（628 問、左の文章なし）の再変換は、中央値が 112 ms から 44 ms、p95 が 475 ms から 354 ms になった。正解率は 82.5% のままで、候補の一覧も 628 問すべてで変わらない。左の文章がある文を含む v1（200 通り）は 117 ms から 59 ms。打鍵ごとの変換は 21 ms のまま。再変換の間だけ、使うスレッドが 2 つ増える。
