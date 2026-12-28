# 構成要素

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
| `crates/user-dictionary-sync` | ライブラリ | ユーザー辞書の同期の形式・合成・`user_dictionary.json` の読み書き・同期フォルダーの入出力。server と設定アプリが使う |
| `crates/google-drive` | ライブラリ | Google ドライブへのログイン、許可の保存、API、手元の写しの受け取りと送信。server と設定アプリが使う |
| `crates/launcher` | `launcher.exe` | server と ui を起動し、ui が終わったら起動し直す。server の終了はログに残すだけで、起動し直さない。昇格した `--update` は自動アップデート、`--update-now` は設定アプリの「今すぐ更新」 |
| `crates/update-feed` | ライブラリ | 配信元の最新版の取得と解析、適用してよい版の判定。launcher と設定アプリで使う |
| `crates/shared` | ライブラリ | gRPC 定義、設定 `AppConfig`、パイプの名前と接続、優先度、ログ |
| `frontend` | `kuzukey-settings.exe`（Tauri 2） | 設定画面、ユーザー辞書の編集、お問い合わせの送信 |
| `installer` | `kuzukey-setup.exe` | Inno Setup による配布 |
