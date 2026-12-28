# DESIGN.md

## 目的

KuzuKey は Windows の TSF（Text Services Framework）上で動く日本語 IME です。かな漢字変換には AzooKeyKanaKanjiConverter を Rust に移植したエンジンを使います（ニューラル変換 Zenzai は CPU 専用で、既定は無効）。現在のコードは azooKey-Windows のソースを取り込んだもので、ここから作り直していきます（出典は `NOTICE.md`）。

## 構成要素

| 要素 | 成果物 | 責務 |
| --- | --- | --- |
| `crates/client` | `kuzukey_windows.dll`（x64・x86） | TSF テキストサービス。キー入力の処理、未確定文字列の編集、言語バーと入力モード |
| `crates/server` | `kuzukey-server.exe` | 変換サーバー。`engine/rust` の変換エンジンを直接呼び、候補を返す |
| `engine` | 絵文字辞書のコピー元、変換辞書の元 | AzooKeyKanaKanjiConverter（`6da8174`）の subtree。Swift ソースは移植の比較元。辞書と絵文字辞書はサブモジュール |
| `engine/rust` | ライブラリ crate と `anco` CLI | 変換エンジンの Rust 移植。ルートとは別の Cargo workspace（ルートの `exclude`）。server が path 依存で使う |
| `crates/ui` | `ui.exe` | 候補ウィンドウ（語釈を含む）と入力モード表示 |
| `crates/rewrite` | ライブラリ | 選択した文章の言い換えと翻訳。固定プロンプト、入出力の検査、モデルの取得と検証、推論（server が子プロセス `--rewrite-worker` で動かす） |
| `crates/gloss` | ライブラリと `gloss-build` | 語釈の辞書 `Gloss\gloss.bin` の形式・検索と、Wiktionary 日本語版・日本語 WordNet・Wikipedia 日本語版・AI が書いた補いからの生成。ui が使う |
| `crates/document-words` | ライブラリ | 文書（テキスト・PDF・docx・pptx・xlsx）から、ユーザー辞書に足す言葉と読みを拾う。設定アプリが使う |
| `crates/dictionary` | `dictionary-build`・`affinity-build` | 配布する変換辞書の生成。Mozc の辞書と azooKey の辞書を混ぜ、文章から数えた単語と相性の点数と、片仮名の読みで引く英単語・ゲームタイトルと、人名を足す（`scripts/Build-Dictionary.ps1` から使う） |
| `crates/launcher` | `launcher.exe` | server と ui を起動し、server の終了をログに残す（起動し直しはしない）。昇格した `--update` は自動アップデート、`--update-now` は設定アプリの「今すぐ更新」 |
| `crates/update-feed` | ライブラリ | 配信元の最新版の取得と解析、適用してよい版の判定。launcher と設定アプリで使う |
| `crates/shared` | ライブラリ | gRPC 定義、設定 `AppConfig`、パイプの名前と接続、優先度、ログ |
| `frontend` | `kuzukey-settings.exe`（Tauri 2） | 設定画面、ユーザー辞書の編集、お問い合わせの送信 |
| `installer` | `kuzukey-setup.exe` | Inno Setup による配布 |

server と ui は、ほかのアプリが CPU を使い切っていても入力に応えられるよう、起動時に自分の優先度を「高」にする（`shared::priority`）。ログオンタスクの `Priority` を 7（既定）にすると、起動するプロセスが「通常以下」になるので 4 にしている。

## データの流れ

1. アプリ内で読み込まれた client がキー入力を受け、入力文字を server へ送る（`AppendText` など、`service.proto`）。
2. server は Rust エンジンで変換し、ひらがなと候補（`ComposingText`）を返す。
3. client は未確定文字列を描画し、候補の表示位置・内容・読みを ui へ送る（`window.proto`）。ui は表記と読みで語釈を引き、選んでいる候補の分を横に出す。
4. 確定時に client がアプリへ文字列を書き込み、確定した候補を `ShrinkText`・`ClearText` で server に伝える。server はそれを入力履歴として学習する（保存は確定の 5 秒後にまとめ、`%APPDATA%\KuzuKey\learning` に置く）。利用者が「訂正の記録」をオンにしたとき（既定はオフ）は、最初の変換と違う確定を、誤変換を調べるために `%LOCALAPPDATA%\KuzuKey\corrections.jsonl` にも残す（変換には使わない）。

入力中の応答には、前に確定した文と辞書の言葉から作る予測候補も付けます。確定済みの文字列を選んで変換し直す再変換では、client が選択した文字列を送り（`Reconvert`）、server が読みを推定して文節変換を始めます。どちらも [docs/design/prediction-and-reconversion.md](docs/design/prediction-and-reconversion.md) にあります。選択した文章の言い換え（`Rewrite`）は、engine の入力中の状態に触れず、選んだ言い換え方の案を 1 つ返します（[docs/design/rewrite.md](docs/design/rewrite.md)）。選択の上の「言い換え・翻訳」ボタンだけは、ui ではなく client の DLL が自分の窓で描きます。言い換え方の一覧と「置き換える」のクリックは、ui から client へウィンドウメッセージで戻します。

言い換えの詳細は次に分けています。

- [docs/design/rewrite-list-and-commit.md](docs/design/rewrite-list-and-commit.md): 一覧と箱、確定のしかた
- [docs/design/rewrite-selection-button.md](docs/design/rewrite-selection-button.md): 選択の上のボタン
- [docs/design/rewrite-model.md](docs/design/rewrite-model.md): モデルと指示
- [docs/design/rewrite-model-download.md](docs/design/rewrite-model-download.md): モデルの取得
- [docs/design/rewrite-text-checks.md](docs/design/rewrite-text-checks.md): 文章の受け付けと案の検査
- [docs/design/rewrite-performance.md](docs/design/rewrite-performance.md): 実測と設定値

3 プロセスは名前付きパイプ上の gRPC（tonic）で通信します。client はつながらない間、キーをアプリに通します（IME がアプリを止めないため）。パイプの分け方、設定とユーザー辞書の読み書きの分担は [docs/design/ipc-and-settings.md](docs/design/ipc-and-settings.md) にあります。

## 設計判断

- **IME 本体を DLL とプロセスに分ける**: TSF の DLL は全アプリに読み込まれ、32 ビットアプリ用に x86 版も要ります。重い変換エンジンや GPU 依存を別プロセスに置くことで、DLL を軽く保ち、エンジンの異常がアプリを落とさないようにしています。代わりに IPC の契約を 3 プロセスで揃える必要があります。
- **候補ウィンドウを別プロセス（ui）にする**: 描画を client から切り離し、UIAccess で前面表示するためです。配信版は uiAccess のマニフェストと署名・Program Files で OS から得るので、常駐は昇格しません。
- **語釈は同梱の辞書を ui が引く**: 入力内容を外部に送らずに引くためです。読みを一緒に渡して、同じ表記の別の語を区別します。常駐するメモリを抑えるため、ui は索引とキーだけを持ち、語釈は引くたびにファイルから読みます。辞書が無い・壊れているときも候補は出ます。代わりにインストーラーにデータが加わり、その内容はビルド時に固定したダンプの時点のものになります。
- **校正支援と候補の絞り込みは server だけが持つ**: 判定と設定の読み込みを 1 か所にまとめるためです。client は説明の文字列を渡し、ui は表示するだけです。
- **ログは手元に残し、利用者が選んだときだけ送る**: 不具合を調べるため、警告やエラーを `%APPDATA%\KuzuKey\logs` に書きます。利用者が書き換えられる場所なので、昇格したプロセスは書きません。代わりに、管理者として動くアプリで起きたことは残りません。
- **Zenzai は CPU だけの静的リンクにする**: llama.cpp を server に静的に組み込み、モデルをインストーラーに同梱します。GPU は SDK とバイナリの分割が要るので対象外で、AVX2 などの無い CPU では使えません。モデルとスレッド数の選び方は [docs/design/zenzai-inference.md](docs/design/zenzai-inference.md) にあります。
- **言い換えのモデルは同梱せず、推論は子プロセスにする**: 使う人だけが取得し、使わないときはメモリを返せるようにするためです。llama.cpp の異常終了が server（IME）を巻き込まないようにする目的もあります。理由は [docs/design/rewrite.md](docs/design/rewrite.md) にあります。
- **変換候補の点数と並びは、Mozc の点数・単語の相性・辞書だけの変換で補う**: 同音語や区切りの誤りを減らすためです。特定の語や文を名指しした点数は置きません。代わりに辞書が約 175 MB になります。理由と仕組みは [docs/design/conversion-scoring.md](docs/design/conversion-scoring.md) にあります。
- **変換エンジンは Rust 移植版を server から直接呼ぶ**: Swift for Windows への依存をなくすため、`engine/rust` に移植した（ADR-027 で Swift への fallback を外した）。同一性は Swift 版 `anco` の入出力を記録して Rust 版で再生して確かめ、同点候補の順序だけは辞書の出現順に固定する（決定記録は `engine/rust/DECISIONS.md`）。

## 不変条件

- client はパニックしない（全アプリに読み込まれるため、パニックはデスクトップ全体を不安定にする）。
- proto とパイプ名は client・server・ui で一致させる。
- x64 と x86 の DLL は同じソースから作り、両方を登録する。
- 読めない学習ファイルは無いものとして扱わず、保存を失敗させて次にやり直す（空として書き出すと長期の学習が消えるため。ADR-054）。
- キー入力・変換候補・入力履歴は、ログに書かず、外部へ送らない。利用者の情報を外部へ送るのは、設定アプリのお問い合わせを本人が送信したときだけにする。言い換える文章と言い換えの候補も同じ。
