# AGENTS.md

KuzuKey は azooKey-Windows（取り込み元コミットは `NOTICE.md`）を出発点にした Windows 向け日本語 IME です。全体の構成は [DESIGN.md](DESIGN.md)、利用者向けの導入手順は [README.md](README.md)、ビルド手順は [docs/agents/build-and-release.md](docs/agents/build-and-release.md) を参照してください。

## 構成

- `crates/client`: TSF テキストサービス（`kuzukey_windows.dll`）。x64 と x86（`i686-pc-windows-msvc`）の両方でビルドされる。
- `crates/server`: 変換サーバー（`kuzukey-server.exe`）。`engine/rust` の変換エンジン（Rust 移植）を path 依存で直接呼ぶ。辞書は exe の隣の `Dictionary`・`EmojiDictionary`（導入先では `-<版>` が付く）。`tests/` のテストは配布するものと同じ辞書を使うので、先に `scripts/Build-Dictionary.ps1` を実行する（`src` の中のテストはサブモジュールの辞書を使う）。ニューラル変換（Mitsume。設定と feature の名前は `zenzai` のまま）は feature `zenzai-cpu` のときだけ有効（全体ビルドが付ける）。モデル・`third_party/mitsume-engine`・`llama-cpp-2` を変える前に [docs/agents/mitsume-model.md](docs/agents/mitsume-model.md) を読む。
- `crates/ui`: 候補ウィンドウ・入力モード表示（`ui.exe`。tao + wry の WebView2）。見た目（フォント・配色）・語釈の表示・一覧のキー操作とクリック（client 側も）を変える前に [docs/agents/candidate-window.md](docs/agents/candidate-window.md) を読む。
- `crates/gloss`: 候補ウィンドウに出す語釈の辞書（`Gloss\gloss.bin`。導入先では `Gloss-<版>`）の形式・読み込みと、それを作る `gloss-build`。変える前に [docs/agents/gloss-lookup.md](docs/agents/gloss-lookup.md)（出典・ライセンス表示を含む）を読む。Wikipedia 由来の語釈データ、その抽出コード、ダンプ、変換辞書の Mozc のコミットを変える前に [docs/agents/gloss-wikipedia.md](docs/agents/gloss-wikipedia.md) を読む。
- `crates/rewrite`: 文章の言い換え（プロンプト・検査・モデルの取得・推論。推論は server の子プロセス）。モデル・プロンプト・取得・子プロセスを変える前に [docs/design/rewrite.md](docs/design/rewrite.md) を読む。
- `crates/dictionary`: 配布する変換辞書（`Dictionary`）を Mozc・azooKey の辞書と `data` の表から作る。`scripts/Build-Dictionary.ps1` が `target/dictionary` に出力する（同梱の `Dictionary\LICENSE.txt` も作る）。`data` にはスクリプトで作り直すので手で直さない表があるため、語を足す前と、品詞の対応・点数・表を変える前に `crates/dictionary/data/README.md` を読む。
- `crates/document-words`: 設定アプリの「文書から追加」が使う、文書からの言葉の拾い出しと読み付け。特定の語を名指しした表は持たない。テストは `scripts/Build-Dictionary.ps1` が作る辞書を使う。
- `crates/user-dictionary-sync`: 他の PC とのユーザー辞書の同期。server と設定アプリが使う。このクレートや `user_dictionary.json` の読み書きを変える前に [docs/agents/dictionary-sync.md](docs/agents/dictionary-sync.md) を読む。形式と合成規則は [docs/agents/dictionary-sync-format.md](docs/agents/dictionary-sync-format.md)。
- `crates/google-drive`: Google ドライブに直接つなぐ同期（ログイン・許可の保存・API・手元の写しの受け取りと送信）。server と設定アプリが使う。client からは依存しない。変える前に [docs/agents/dictionary-sync.md](docs/agents/dictionary-sync.md) と [docs/agents/google-drive-sync.md](docs/agents/google-drive-sync.md) を読む。
- `crates/launcher`: 引数なしはログオンタスク「KuzuKey Startup」（昇格しない）が起動し、server と ui を起動する。`--update` は昇格タスクが起動する自動アップデート専用。`--update-now` は設定アプリの「今すぐ更新」が UAC で起動する。変える前に [docs/agents/auto-update.md](docs/agents/auto-update.md) を読む（R2 配信の形もここ）。
- `crates/update-feed`: 配信元の最新版の取得と解析、適用してよい版の判定。launcher の自動アップデートと、設定アプリの「アップデート確認」「今すぐ更新」が使う。client からは依存しない。
- `crates/shared`: gRPC 定義（`service.proto`、`window.proto`）と設定 `AppConfig`。
- `frontend`: Tauri 2 製の設定アプリ（`kuzukey-settings.exe`）。画面・配色・ユーザー辞書の受け渡し・お問い合わせの送信を変える前に [docs/agents/settings-app.md](docs/agents/settings-app.md) を読む。
- `installer`: Inno Setup スクリプト。導入先は `%ProgramFiles%\KuzuKey` に固定する（更新タスクが昇格して起動し、ui.exe の uiAccess もここでだけ効くので、利用者が書ける場所に置かない）。同梱物は `shared::install_dir()` から読む。

## コマンド

- 全体ビルド: `cargo make build --release`（引数を省くとデバッグビルド）。手順の正本は `.github/workflows/actions.yml`。順序・必要なツール・依存更新・署名は [docs/agents/build-and-release.md](docs/agents/build-and-release.md) を読む。
- 変換の順位・辞書・ニューラル変換の扱いを変えるときは、変更の前後で変換の品質を測る。測り方と注意は [docs/agents/quality-measurement.md](docs/agents/quality-measurement.md) を読む。
- Rust だけを確かめるなら `cargo build -p <crate>` で足りる。整形は `cargo fmt`（全体ビルドでも走る）。
- CI（`actions.yml`）は PR と手動の起動だけで動き、版タグの `release.yml` はテストを走らせないので、リリース前に手元か手動の CI でテストを確かめる。
- CI・キャッシュ・リリース署名や、`Makefile.toml` の `build` タスクを変える前に [docs/agents/release-ci.md](docs/agents/release-ci.md) を読む。

## 守ること

- C ランタイムの静的リンク、常駐を昇格させないこと、client の DLL で panic させずほかのプログラムを起動しないこと、IPC の契約を client・server・ui で同時に合わせることは、別プロセスの配布で実行時にしか壊れない制約です。client・常駐・`.proto`・パイプ・リンク設定を変える前に [docs/agents/process-boundaries.md](docs/agents/process-boundaries.md) を読む。
- 設定ファイルは `%APPDATA%\KuzuKey\settings.json`（`shared::AppConfig`）。項目を足すときは既存ファイルが読めるよう既定値を持たせる。client（AppContainer のアプリでは settings.json を読めない）と server のどちらが設定を読むかや、client が server・ui につなぐ処理を変える前に [docs/agents/settings-flow.md](docs/agents/settings-flow.md) を読む。
- 配布版のログは `shared::log`（`%APPDATA%\KuzuKey\logs`）に残す。残すエラーは `shared::log_error!`（client は `tracing::warn!`・`error!`）で書く。IME なので、入力した文字や変換候補を本文に引用符なしで入れない（引用符の中は伏せ、panic は場所だけを書く）。昇格しているプロセスでは書かない。
- このリポジトリのリリースの X 告知は日本語で書く。
- 取り込み元のライセンス表示（`LICENSE`、`NOTICE.md`）は残す。名前は KuzuKey に改めてあり（azooKey の作者の許諾により azooKey の名前は使わない）、識別子・パス・CLSID・パイプ名を変えると既存インストールの登録と設定が引き継がれないので、変えるときは影響をまとめて扱う。
- 動作確認で IME の `regsvr32` 登録や server の起動をするのは、仮想マシンなど専用環境で行う（常用 PC では導入済みの KuzuKey とパイプ・設定が重なるため）。

## engine/

- `engine/` は AzooKeyKanaKanjiConverter の subtree。本家を取り込む前に [docs/agents/engine-update.md](docs/agents/engine-update.md) を読む。
- `engine/rust/` はエンジンの Rust 移植で、ルートとは別の Cargo workspace（`app/` はさらに別）。確かめるときは `engine/rust` で `cargo test`。守る挙動は `engine/rust/RULES.md`、方針は `DECISIONS.md`。lint で `unsafe`・`unwrap`・`panic` を禁じているのは server に組み込む前提のため。
