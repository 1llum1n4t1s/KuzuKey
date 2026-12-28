# 文章の言い換え

範囲選択した文章を、選んだ言い換え方（誤字を直して整える・丁寧・くだけた・短く）で LLM が書き直します。先に言い換え方の一覧を出し、選んだものだけを 1 案作って、語釈と同じ見た目の箱に全文を出します。一覧の最後の行は、設定（`rewrite.translate_to`。既定は英語）の言語への翻訳です。日本語を含まない文章では、日本語への翻訳だけを出し、選ばせずにすぐ始めます。翻訳先が中国語で、かなの無い漢字だけの文章は、中国語かもしれないので「日本語に翻訳」と「中国語に翻訳」の 2 行だけを出します。

## 決定と理由

- **モデル**: Hy-MT3-1.8B（Q4_K_M、約 1.35 GB、Apache License 2.0）を言い換えと翻訳の両方に使います。インストーラーには同梱せず、既定はオフです。版・ハッシュ・選んだ理由・指示の書き方は [rewrite-model.md](rewrite-model.md)。
- **子プロセス**: server が `kuzukey-server.exe --rewrite-worker` を必要なときに起動し、60 秒使わなければ終えます。llama.cpp の異常終了は Rust で受け止められず、server が落ちるとサインインし直すまで IME が使えないためです。プロセスを終えれば約 2.1 GB が確実に返り、高い優先度の server で打鍵と CPU を取り合うことも避けられます。engine の llama backend（private な `OnceLock`）とも衝突しません。子との通信は標準入出力の 1 行 JSON です。
- **engine の順番に入れない**: `Rewrite` は server streaming で、打鍵の変換を待たせません。受信をやめると取り消します。
- **取得は server**: 設定アプリを閉じても続き、SHA-256 を照合してから使います。再開・再試行・配信元の扱いは [rewrite-model-download.md](rewrite-model-download.md)。
- **文書は利用者の操作でだけ書き換える**: 先に言い換え方を選んで 1 案だけ作り、「置き換える」か Enter で確定するまで文書に触れません。一覧と箱の操作、確定と終了の条件は [rewrite-list-and-commit.md](rewrite-list-and-commit.md)。

## 選択の上のボタン

範囲選択の上の「言い換え・翻訳」ボタンは、client の DLL が自分の窓で描きます。出す条件と描き方は [rewrite-selection-button.md](rewrite-selection-button.md)。

## 失敗の扱い

`Rewrite` は、使えないとき `failed_precondition`、受け付けない文章は `invalid_argument`、取り消しは `cancelled`、60 秒を超えたら `deadline_exceeded`（子プロセスには取り消しを送り、15 秒応答が無いときだけ終えます。モデルの読み込み中は応答できないので 120 秒まで待ちます）、子プロセスが起動できない・終了したら `unavailable`、推論の失敗は `internal` を返します。client は、どれも「うまく言い換えられませんでした」（翻訳は「うまく翻訳できませんでした」）と箱に出し、同じ行を選べばもう一度頼みます。

`GetRewriteStatus` は、対応していない CPU ではオフでも `UNSUPPORTED`、オンにした直後は `VERIFYING` を返します。

## 実測

CPU 4 スレッドで、2 回目以降の 30 字前後は 2 秒以内、常駐メモリは最大で約 2.1 GB です。測定値と期限などの設定値は [rewrite-performance.md](rewrite-performance.md)。

## 守ること

- 言い換える文章と案は、ログに書かず、外部へ送りません。子プロセスは `shared::log` に書かず、server はエラーの種類だけを記録します。`#[instrument]` の引数に本文を残しません。
- 利用者の文章は特殊トークンとして解釈させず、長さと行数は client と server の両方で確かめます。行の分け方と案を捨てる条件は [rewrite-text-checks.md](rewrite-text-checks.md)。
- パスワードなどの欄、言い換えが使えないとき、server につながらないときは、キーをアプリに通します。
- 言い換えた文は学習しません。
