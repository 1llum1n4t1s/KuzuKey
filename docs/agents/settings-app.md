# 設定アプリ（frontend）

## 画面と配色

- 画面は `components/page.tsx`（`Page`・`Section`・`Card`・`SettingRow`・`SubRow`・`LoadState`）と `components/option-select.tsx` の部品で組み、面や選択欄のクラスを直書きしない。ページの見出しとアイコンは `lib/menu.ts` から取る。
- 配色は `src/index.css` が正本。タイトルバーの色（`src-tauri/src/lib.rs` の `window_colors`）は `--background`・`--foreground` と同じ値にそろえる（タイトルバーを窓の色に溶け込ませるため）。

## ファイルとダイアログ

- ダイアログは Rust 側からだけ呼び、capabilities は足さない。
- ユーザー辞書のインポート・エクスポートの解析と生成は `src-tauri/src/dictionary_transfer.rs` に置き、ファイルにもダイアログにも触れさせない。
- 「文書から追加」は `src-tauri/src/document_import.rs` が受け、拾い出しは `crates/document-words` が行う。配布する辞書（`Dictionary`）で文章を区切り、変換エンジンで今の変換に出ない語だけを残す。

## お問い合わせ

- 送信は `src-tauri/src/support.rs`。API の契約は Kagayoi.Support リポジトリの `contracts/openapi.yaml`。画面の Origin はサービスが受け付けないので、通信は Rust 側で行う。
- デバッグビルドだけ `KUZUKEY_SUPPORT_BASE_URL=http://127.0.0.1:<port>` で手元の Worker に向けられる。
- 添付するログは `support/logs.rs` がまとめる（サービスの `diagnostics` の上限は 2 万文字）。利用者が添付を選んだときだけ、画面で見せた文をそのまま送る。

## 配布

- Tauri のセットアップは作らず（`--no-bundle`）、`kuzukey-settings.exe` として Inno Setup のインストーラーが入れる。
