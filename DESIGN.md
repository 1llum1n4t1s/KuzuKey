# DESIGN.md

## 目的

KuzuKey は Windows の TSF（Text Services Framework）上で動く日本語 IME です。かな漢字変換には AzooKeyKanaKanjiConverter を Rust に移植したエンジンを使います（ニューラル変換は Mitsume。CPU 専用で、既定は無効）。現在のコードは azooKey-Windows のソースを取り込んだもので、ここから作り直していきます（出典は `NOTICE.md`）。

## 構成要素

実行時は、全アプリに読み込まれる TSF の DLL（`crates/client`）、変換サーバー（`crates/server`。`engine/rust` の変換エンジンを直接呼ぶ）、候補ウィンドウ（`crates/ui`）の 3 プロセスが中心で、設定アプリ（`frontend`）と起動・更新の `crates/launcher` が周りを支えます。要素ごとの成果物と責務は [docs/design/components.md](docs/design/components.md) にあります。

server と ui は、ほかのアプリが CPU を使い切っていても入力に応えられるよう、起動時に自分の優先度を「高」にする（`shared::priority`）。ログオンタスクの `Priority` を 7（既定）にすると、起動するプロセスが「通常以下」になるので 4 にしている。

## データの流れ

1. アプリ内で読み込まれた client がキー入力を受け、入力文字を server へ送る（`AppendText` など、`service.proto`）。
2. server は Rust エンジンで変換し、ひらがなと候補（`ComposingText`）を返す。
3. client は未確定文字列を描画し、候補の表示位置・内容・読みを ui へ送る（`window.proto`）。ui は表記と読みで語釈を引き、選んでいる候補の分を横に出す。
4. 確定時に client がアプリへ文字列を書き込み、確定した候補を `ShrinkText`・`ClearText` で server に伝える。server はそれを入力履歴として学習する（保存は確定の 5 秒後にまとめ、`%APPDATA%\KuzuKey\learning` に置く）。利用者が「訂正の記録」をオンにしたとき（既定はオフ）は、最初の変換と違う確定を、誤変換を調べるために `%LOCALAPPDATA%\KuzuKey\corrections.jsonl` にも残す（変換には使わない）。

入力中の応答には、前に確定した文と辞書の言葉から作る予測候補も付けます。確定済みの文字列を選んで変換し直す再変換では、client が選択した文字列を送り（`Reconvert`）、server が読みを推定して文節変換を始めます。どちらも [docs/design/prediction-and-reconversion.md](docs/design/prediction-and-reconversion.md) にあります。選択した文章の言い換え（`Rewrite`）は、engine の入力中の状態に触れず、選んだ言い換え方の案を 1 つ返します（[docs/design/rewrite.md](docs/design/rewrite.md)）。選択の上の「言い換え・翻訳」ボタンだけは、ui ではなく client の DLL が自分の窓で描きます。言い換え方の一覧と「置き換える」のクリック、変換候補の×は、ui から client へウィンドウメッセージで戻します。

3 プロセスは名前付きパイプ上の gRPC（tonic）で通信します。client はつながらない間、キーをアプリに通します（IME がアプリを止めないため。入力中に接続が無くなったときだけ、最初の 1 キーは入力を終えるのに使います）。server が動いていて応答が遅いだけの間は、打った文字をアプリに通さず入力中のまま client にためます（通すとローマ字のまま文書に入るため。詳細は [docs/agents/client-connection.md](docs/agents/client-connection.md)）。パイプの分け方、設定とユーザー辞書の読み書きの分担は [docs/design/ipc-and-settings.md](docs/design/ipc-and-settings.md) にあります。

## 設計判断

- **IME 本体を DLL とプロセスに分ける**: TSF の DLL は全アプリに読み込まれ、32 ビットアプリ用に x86 版も要ります。重い変換エンジンを別プロセスに置くことで、DLL を軽く保ち、エンジンの異常がアプリを落とさないようにしています。代わりに IPC の契約を 3 プロセスで揃える必要があります。
- **候補ウィンドウを別プロセス（ui）にする**: 描画を client から切り離し、UIAccess で前面表示するためです。配信版は uiAccess のマニフェストと署名・Program Files で OS から得るので、常駐は昇格しません。
- **語釈は同梱の辞書を ui が引く**: 入力内容を外部に送らずに引くためです。読みを一緒に渡して、同じ表記の別の語を区別します。常駐するメモリを抑えるため、ui は索引とキーだけを持ち、語釈は引くたびにファイルから読みます。辞書が無い・壊れているときも候補は出ます。代わりにインストーラーにデータが加わり、その内容はビルド時に固定したダンプの時点のものになります。
- **校正支援と候補の絞り込みは server だけが持つ**: 判定と設定の読み込みを 1 か所にまとめるためです。client は説明の文字列を渡し、ui は表示するだけです。
- **Google ドライブの同期は、手元の写しを同期フォルダーとして扱う**: 開発者のサーバーを通さずに同期し、合成の処理をフォルダー同期と共用するためです。許可は KuzuKey が作ったファイルだけの `drive.file` にするので、Google ドライブのアプリが置いたファイルは見えず、そのフォルダーを選んだ端末とはそろいません。仕組みは [docs/agents/dictionary-sync.md](docs/agents/dictionary-sync.md) にあります。
- **ログは手元に残し、利用者が選んだときだけ送る**: 不具合を調べるため、警告やエラーを `%APPDATA%\KuzuKey\logs` に書きます。利用者が書き換えられる場所なので、昇格したプロセスは書きません。代わりに、管理者として動くアプリで起きたことは残りません。
- **ニューラル変換は CPU だけの静的リンクにする**: Mitsume のエンジンと ggml を server に静的に組み込み、モデルは有効にした利用者の PC が取得します。GPU は SDK とバイナリの分割が要るので対象外で、AVX2 などの無い CPU では使えません。モデルの選び方は [docs/design/neural-conversion.md](docs/design/neural-conversion.md) にあります。
- **言い換えのモデルは同梱せず、推論は子プロセスにする**: 使う人だけが取得し、使わないときはメモリを返せるようにするためです。llama.cpp の異常終了が server（IME）を巻き込まないようにする目的もあります。理由は [docs/design/rewrite.md](docs/design/rewrite.md) にあります。詳細: [一覧と確定](docs/design/rewrite-list-and-commit.md)、[モデルの取得](docs/design/rewrite-model-download.md)、[モデルと指示](docs/design/rewrite-model.md)、[実測と設定値](docs/design/rewrite-performance.md)、[選択の上のボタン](docs/design/rewrite-selection-button.md)、[受け付けと案の検査](docs/design/rewrite-text-checks.md)。
- **変換候補の点数と並びは、Mozc の点数・単語の相性・辞書だけの変換で補う**: 同音語や区切りの誤りを減らすためです。特定の語や文を名指しした点数は置きません。代わりに辞書が約 175 MB になります。理由と仕組みは [docs/design/conversion-scoring.md](docs/design/conversion-scoring.md) にあります。
- **変換エンジンは Rust 移植版を server から直接呼ぶ**: Swift for Windows への依存をなくすため、`engine/rust` に移植した（ADR-027 で Swift への fallback を外した）。同一性は Swift 版 `anco` の入出力を記録して Rust 版で再生して確かめ、同点候補の順序だけは辞書の出現順に固定する（決定記録は `engine/rust/DECISIONS.md`）。

## 不変条件

- client はパニックしない（全アプリに読み込まれるため、パニックはデスクトップ全体を不安定にする）。
- proto とパイプ名は client・server・ui で一致させる。
- x64 と x86 の DLL は同じソースから作り、両方を登録する。
- 読めない学習ファイルは無いものとして扱わず、保存を失敗させて次にやり直す（空として書き出すと長期の学習が消えるため。ADR-054）。
- キー入力・変換候補・入力履歴は、ログに書かず、外部へ送らない。利用者の情報を外部へ送るのは、設定アプリのお問い合わせを本人が送信したときと、本人が始めたユーザー辞書の Google ドライブ同期（本人のドライブへ、登録した語とコンピューター名）だけにする。言い換える文章と言い換えの候補も外部へ送らない。
