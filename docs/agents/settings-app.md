# 設定アプリ（frontend）

## 画面と配色

- 画面は `components/page.tsx`（`Page`・`Section`・`Card`・`SettingRow`・`SwitchRow`・`SubRow`・`LoadState`）と `components/option-select.tsx` の部品で組み、面や選択欄のクラスを直書きしない。行を並べる面は `SettingCard`（区切り線を引く）を使う。ページの見出しとアイコン（lucide。行のアイコンと重ねない）は `lib/menu.ts` から取る。
- 項目の置き場所: 打ち方・文字の幅・入力モードは「入力」、ニューラル変換・補正・候補は「変換」、学習と記録は「学習」、言い換え・翻訳は始めるキーも含めて「言い換え・翻訳」、キーの割り当ては「キー設定」、見た目は「外観」、版・更新（自動と手動）・問い合わせ・ライセンスは「バージョン」。同じ情報を 2 つのページに出さない。`/`（指定なしの既定）・`/dictionary`・`/about?updated` は Rust 側が開くので、パスを変えない。
- 押した本人が使えなくなる操作（処理中のボタン、オフにすると戻せないスイッチ）は、`disabled` でなく `aria-disabled` にしてハンドラーで無視する（`disabled` はキーボードのフォーカスを失う）。押すと消えるボタンは、次に使う場所へフォーカスを移す（移すのは描画が確定した後。`requestAnimationFrame` は描画より先に動くことがある）。応答を待った後は、フォーカスが消えたときだけ移す（利用者が移った先から奪わない）。トリガーの無い確認ダイアログは `ui/alert-dialog.tsx` が開く前の要素へ戻す。
- 左のメニューはページ移動の唯一の手段なので、窓が狭くても隠さない（Windows の文字の拡大で CSS 上の幅が縮むため）。640px 未満ではアイコンだけにし、名前は読み上げと `title` に残す。
- 設定ファイルは `get_config` のたびに読む（外で書き換えた内容を次の保存で戻さないため）。無い項目を補う書き戻しは、起動時だけ、2 つ目の起動でないと分かってから（Tauri の `setup`）行う（先に読んだ古い内容で、1 つ目の保存を上書きしないため）。
- 配色は `src/index.css` が正本。配色の名前を足すときは、`crates/shared` の `THEMES`・`crates/ui/src/palette.css`・`crates/client/src/engine/rewrite_theme.rs`（選択の上の「言い換え・翻訳」ボタン）・`components/theme-provider.tsx`・`window_colors`・`window_scheme`・`index.html` の明暗の判定も合わせる（明るい配色でも、`window_scheme` に無いと自動として扱われ、`index.html` に無いと Windows がダークのとき起動直後に暗く表示される。`pastel-` で始まる名前は `index.html` が明るい配色とみなす）。タイトルバーの色（`src-tauri/src/lib.rs` の `window_colors`）は `--background`・`--foreground` と同じ値にそろえる（タイトルバーを窓の色に溶け込ませるため。`xp` だけは XP の青いタイトルバーにする）。
- server の応答待ちや時間のかかる処理をする Tauri コマンドは `async` にし、待ちは `spawn_blocking` に任せる（同期のコマンドは画面のスレッドで動き、画面が固まるため）。

## 文章の言い換え

- モデルの状態と進み具合は `components/model-status.tsx` に置き、ニューラル変換（`components/zenzai-settings.tsx`）と共用する。表示している間だけ `rewrite_status`・`neural_model_status`（`src-tauri/src/ipc.rs`）を 1 秒ごとに呼ぶ。更新前の server（`Unimplemented`）とつながらない server も、状態として画面に出す。
- スイッチはオンをすぐ保存し、取得に失敗しても戻さない（画面を閉じても server が取得を続けるため）。使えるかどうかは server の `GetClientConfig.rewrite` が決める。モデルの取得は server が行い、設定アプリは行わない。
- 「選択した文章の上にボタンを出す」（`rewrite.selection_button`）と「始めるキー」（`keys.rewrite`）と「翻訳先の言語」（`rewrite.translate_to`）は、言い換えがオフの間は切り替えられない（ニューラル変換の変換プロファイルと同じく、項目は出したまま無効にする）。

## ファイルとダイアログ

- ダイアログは Rust 側からだけ呼び、capabilities は足さない。
- ユーザー辞書のインポート・エクスポートの解析と生成は `src-tauri/src/dictionary_transfer.rs` に置き、ファイルにもダイアログにも触れさせない。
- ユーザー辞書の編集は、一覧を丸ごと保存せず、`edit_user_dictionary`（消す語と足す語）と `add_user_dictionary_words` で 1 語ずつ渡す。選んだ行は位置でなく語（読み・語句・品詞）で覚え、窓に戻ったとき `user_dictionary_modified` が変わっていれば一覧を読み直す。
- 「ほかの PC との同期」（`components/dictionary-sync.tsx`。入口はボタンだけ）は、`src-tauri/src/dictionary_sync.rs` のコマンド（Google へのログインと取り消し・フォルダーの選択・再開・停止・今すぐ同期・状態）を呼ぶ。同期先を読み書きするのは server で、設定アプリはログインと選んだフォルダーを確かめて設定に保存し、server に知らせるだけ。ログインは最大 5 分待つので、設定の保存の順番待ち（`enqueue`）の外で呼ぶ。同期先は `destinations` の 1 つが 1 行になるので、足すときはそこに足し、同期の状態と操作（今すぐ同期・止める・再開）は上の面にまとめたままにする。詳しくは [dictionary-sync.md](dictionary-sync.md)。
- 「入力モード」のアプリの一覧は `src-tauri/src/apps.rs`。server は exe の名前で照合するので、コンソール（IME が動くのは `conhost.exe`）、ストアのアプリの枠、Squirrel の起動役（`Update.exe`）は、文字を受け取るプロセスの exe に置き換えて並べる。
- 「文書から追加」は `src-tauri/src/document_import.rs` が受け、拾い出しは `crates/document-words` が行う。配布する辞書（`Dictionary`）で文章を区切り、変換エンジンで今の変換に出ない語だけを残す。PDF の解析だけは、設定アプリ自身を `--read-pdf` で起動した子プロセス（メモリの上限つき。`pdf_process.rs`）で行う。細工した PDF が解析のスタックやメモリを使い切ると、プロセスごと終わるため。

## お問い合わせ

- 送信は `src-tauri/src/support.rs`。API の契約は Kagayoi.Support リポジトリの `contracts/openapi.yaml`。画面の Origin はサービスが受け付けないので、通信は Rust 側で行う。
- デバッグビルドだけ `KUZUKEY_SUPPORT_BASE_URL=http://127.0.0.1:<port>` で手元の Worker に向けられる。
- 添付するログは `support/logs.rs` がまとめる（サービスの `diagnostics` の上限は 2 万文字）。利用者が添付を選んだときだけ、画面で見せた文をそのまま送る。

## 配布

- Tauri のセットアップは作らず（`--no-bundle`）、`kuzukey-settings.exe` として Inno Setup のインストーラーが入れる。
