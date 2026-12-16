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
| `crates/gloss` | ライブラリと `gloss-build` | 語釈の辞書 `Gloss\gloss.bin` の形式・検索と、Wiktionary 日本語版・日本語 WordNet・Wikipedia 日本語版からの生成。ui が使う |
| `crates/document-words` | ライブラリ | 文書（テキスト・docx）から、ユーザー辞書に足す言葉と読みを拾う。設定アプリが使う |
| `crates/dictionary` | `dictionary-build`・`affinity-build` | 配布する変換辞書の生成。Mozc の辞書と azooKey の辞書を混ぜ、文章から数えた単語と相性の点数を足す（`scripts/Build-Dictionary.ps1` から使う） |
| `crates/launcher` | `launcher.exe` | server と ui を起動・監視。昇格した `--update` は自動アップデート、`--update-now` は設定アプリの「今すぐ更新」 |
| `crates/update-feed` | ライブラリ | 配信元の最新版の取得と解析。launcher と設定アプリで使う |
| `crates/shared` | ライブラリ | gRPC 定義と設定 `AppConfig` |
| `frontend` | Tauri 2 アプリ | 設定画面 |
| `installer` | `kuzukey-setup.exe` | Inno Setup による配布 |

server と ui は、ほかのアプリが CPU を使い切っていても入力に応えられるよう、起動時に自分の優先度を「高」にする（`shared::priority`）。ログオンタスクの `Priority` を 7（既定）にすると、起動するプロセスが「通常以下」になるので 4 にしている。

## データの流れ

1. アプリ内で読み込まれた client がキー入力を受け、入力文字を server へ送る（`AppendText` など、`service.proto`）。
2. server は Rust エンジンで変換し、ひらがなと候補（`ComposingText`）を返す。
3. client は未確定文字列を描画し、候補の表示位置・内容・読みを ui へ送る（`window.proto`）。ui は表記と読みで語釈を引き、選んでいる候補の分を横に出す。
4. 確定時に client がアプリへ文字列を書き込み、確定した候補を `ShrinkText`・`ClearText` で server に伝える。server はそれを入力履歴として学習する（保存は確定の 5 秒後にまとめ、`%APPDATA%\KuzuKey\learning` に置く）。

通信は tonic の gRPC を名前付きパイプ（`\\.\pipe\kuzukey_server_<セッション ID>`、`\\.\pipe\kuzukey_ui_<セッション ID>`）上で行います。パイプはサインインのセッションごとに分け、接続する側は作った側が同じセッションかを確かめます。設定は `%APPDATA%\KuzuKey\settings.json` に保存し、server・ui・設定アプリが `AppConfig` で読みます。client はキー設定とライブ変換の設定を server に `GetClientConfig` で尋ねます（AppContainer のアプリに読み込まれた DLL は `%APPDATA%` を読めないため。結果は 2 秒使い回し、尋ねられないときだけファイルを直接読む）。左文脈は、Zenzai を使わないときは入力の始まりでだけ必要なので（直前に確定した文の続きかを確かめる）、同じ応答でそう分かれば client は入力を始めるときだけ `SetContext` を送ります。ユーザー辞書（`user_dictionary.json`）は設定アプリが書き、server が読んで変換に使います。server は読んだ語を LOUDS にして `%APPDATA%\KuzuKey\user_dictionary_cache` に内容ごとのフォルダーで保存し、作れなければ動的辞書で引きます（ADR-033）。ui は候補を出すたびに外観設定（フォント・配色）を読み直します。

## 設計判断

- **IME 本体を DLL とプロセスに分ける**: TSF の DLL は全アプリに読み込まれ、32 ビットアプリ用に x86 版も要ります。重い変換エンジンや GPU 依存を別プロセスに置くことで、DLL を軽く保ち、エンジンの異常がアプリを落とさないようにしています。代わりに IPC の契約を 3 プロセスで揃える必要があります。
- **候補ウィンドウを別プロセス（ui）にする**: 描画を client から切り離し、UIAccess で前面表示するためです。配信版は uiAccess のマニフェストと署名・Program Files で OS から得るので、常駐は昇格しません。
- **語釈は同梱の辞書を ui が引く**: 入力内容を外部に送らずに引くためです。読みを一緒に渡して、同じ表記の別の語を区別します。辞書が無い・壊れているときも候補は出ます。代わりにインストーラーにデータが加わり、その内容はビルド時に固定したダンプの時点のものになります。
- **Zenzai は CPU だけの静的リンクにする**: llama.cpp を `llama-cpp-2` 経由で server に静的に組み込み、モデル（`zenz.gguf`）をインストーラーに同梱します。GPU（CUDA・Vulkan）は SDK とバイナリの分割が要るので対象外です（ADR-030）。AVX2 などの無い CPU では使えません。
- **ほかの区切り方の文は、辞書だけの変換から足す**: Zenzai は先頭の字から順に表記を決めるので、決まった表記に合わない区切りの文が候補から消えます。server が打鍵ごとに辞書だけの変換も行い、上位 10 件までの文を 2 番目以降に足します（`crates/server/src/engine/alternatives.rs`）。先頭の候補は Zenzai の結果のままです。モデルの点数では並べ直しません。利用者が望む文（「傘無くなった」など）の順位が、辞書の順より良くならなかったためです。
- **変換の点数は Mozc から借り、単語どうしの相性を足す**: 品詞のつながりだけでは「傘無くなった」と「課さなくなった」を区別できません。単語とつながりの点数を Mozc の辞書と混ぜ（ADR-035）、Wikipedia と Web の文章で続くことが多い内容語の組に点を足します（ADR-036）。単語そのものと、隣り合う助詞などとの組の点数も、同じ文章の回数に近づけます（ADR-037）。「債権」と「債券」のような同音の名詞は、離れた前の語に合わないほうを下げます（ADR-039）。どれも全部の単語に同じ式で当て、特定の語や文を名指しした点数は置きません。エンジンを Mozc に替えないのは、Zenzai・学習・ユーザー辞書の作りをそのまま使うためです。代わりに辞書が約 175 MB になります。
- **変換エンジンは Rust 移植版を server から直接呼ぶ**: Swift for Windows への依存をなくすため、`engine/rust` に移植した（ADR-027 で Swift への fallback を外した）。同一性は Swift 版 `anco` の入出力を記録して Rust 版で再生して確かめ、同点候補の順序だけは辞書の出現順に固定する（決定記録は `engine/rust/DECISIONS.md`）。

## 不変条件

- client はパニックしない（全アプリに読み込まれるため、パニックはデスクトップ全体を不安定にする）。
- proto とパイプ名は client・server・ui で一致させる。
- x64 と x86 の DLL は同じソースから作り、両方を登録する。
