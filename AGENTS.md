# AGENTS.md

KuzuKey は azooKey-Windows（取り込み元コミットは `NOTICE.md`）を出発点にした Windows 向け日本語 IME です。全体の構成は [DESIGN.md](DESIGN.md)、利用者向けの導入手順は [README.md](README.md)、ビルド手順は [docs/agents/build-and-release.md](docs/agents/build-and-release.md) を参照してください。

## 構成

- `crates/client`: TSF テキストサービス（`kuzukey_windows.dll`）。x64 と x86（`i686-pc-windows-msvc`）の両方でビルドされる。
- `crates/server`: 変換サーバー（`kuzukey-server.exe`）。`engine/rust` の変換エンジン（Rust 移植）を path 依存で直接呼ぶ。辞書は exe の隣の `Dictionary`・`EmojiDictionary`。テストは配布するものと同じ辞書を使うので、先に `scripts/Build-Dictionary.ps1` を実行する。Zenzai は feature `zenzai-cpu` のときだけ有効（全体ビルドが付ける。`cargo build -p kuzukey-server` だけなら無効）。モデルか `llama-cpp-2` を変える前に [docs/agents/zenzai-model.md](docs/agents/zenzai-model.md) を読む。
- `crates/ui`: 候補ウィンドウ・入力モード表示（`ui.exe`。tao + wry の WebView2）。見た目（フォント・配色）か語釈を変える前に [docs/agents/candidate-window.md](docs/agents/candidate-window.md) を読む。
- `crates/gloss`: 候補ウィンドウに出す語釈の辞書（`Gloss\gloss.bin`）の形式・読み込みと、Wiktionary 日本語版・日本語 WordNet・Wikipedia 日本語版から作る `gloss-build`。データは CC BY-SA 4.0 と NICT のライセンスなので、`NOTICE.md` の表示と `Gloss\LICENSE.txt` を残す。
- `crates/dictionary`: 配布する変換辞書（`Dictionary`）を Mozc と azooKey の辞書から作る。`scripts/Build-Dictionary.ps1` が `target/dictionary` に出力する（同梱の `Dictionary\LICENSE.txt` も作る）。品詞の対応か、単語と相性の点数の表を作り直す前に `crates/dictionary/data/README.md` を読む。
- `crates/document-words`: 設定アプリの「文書から追加」が使う、文書からの言葉の拾い出しと読み付け。配布する辞書（`Dictionary`）で文章を区切り、変換エンジンで今の変換に出ない語だけを残す。特定の語を名指しした表は持たない。テストは `scripts/Build-Dictionary.ps1` が作る辞書を使う。
- `crates/launcher`: 引数なしはログオンタスク「KuzuKey Startup」（昇格しない）が起動し、server と ui を起動する。`--update` は昇格タスクが起動する自動アップデート専用。`--update-now` は設定アプリの「今すぐ更新」が UAC で起動する。変える前に [docs/agents/auto-update.md](docs/agents/auto-update.md) を読む（R2 配信の形もここ）。
- `crates/update-feed`: 配信元の最新版の取得と解析。launcher の自動アップデートと、設定アプリの「アップデート確認」「今すぐ更新」が使う。client からは依存しない。
- `crates/shared`: gRPC 定義（`service.proto`、`window.proto`）と設定 `AppConfig`。
- `frontend`: Tauri 2 製の設定アプリ。ユーザー辞書のインポート・エクスポートの解析と生成は `src-tauri/src/dictionary_transfer.rs`（ファイルにもダイアログにも触れない）。お問い合わせフォームの送信は `src-tauri/src/support.rs`（API の契約は Kagayoi.Support リポジトリの `contracts/openapi.yaml`。デバッグビルドだけ `KUZUKEY_SUPPORT_BASE_URL=http://127.0.0.1:<port>` で手元の Worker に向けられる）。添付するログは `support/logs.rs` がまとめる（サービスの `diagnostics` の上限は 2 万文字）。ダイアログは Rust 側からだけ呼び、capabilities は足さない。配色は `src/index.css` が正本で、タイトルバーの色（`src-tauri/src/lib.rs` の `window_colors`）は `--background`・`--foreground` と同じ値にそろえる。画面は `components/page.tsx`（`Page`・`Section`・`Card`・`SettingRow`・`SubRow`・`LoadState`）と `components/option-select.tsx` の部品で組み、面や選択欄のクラスを直書きしない。ページの見出しとアイコンは `lib/menu.ts` から取る。Tauri のセットアップは作らず（`--no-bundle`）、`kuzukey-settings.exe` として Inno が入れる。
- `installer`: Inno Setup スクリプト。導入先は `%ProgramFiles%\KuzuKey` に固定する（更新タスクが昇格して起動し、ui.exe の uiAccess もここでだけ効くので、利用者が書ける場所に置かない。旧版の `%APPDATA%\KuzuKey` の本体は導入時に消して利用者データだけ残す）。同梱物は `shared::install_dir()` から読む。

## コマンド

- 全体ビルド: `cargo make build --release`（引数を省くとデバッグビルド）。手順の正本は `.github/workflows/actions.yml`。順序・必要なツール・依存更新・署名は [docs/agents/build-and-release.md](docs/agents/build-and-release.md) を読む。
- Rust だけを確かめるなら `cargo build -p <crate>` で足りる。整形は `cargo fmt`（全体ビルドでも走る）。
- CI（`actions.yml`）は PR と手動の起動で、Windows ランナーの全体ビルドと、ルートと `engine/rust` の `cargo test` を別の job で並列に行う。プッシュでは動かない（版タグは `release.yml` がビルドして配信する。テストは走らないので、リリース前に手元か手動の CI で確かめる）。

## 守ること

- C ランタイムは `.cargo/config.toml` で静的にリンクする（インストーラーは Visual C++ 再頒布パッケージを入れない）。C++ の部品を足すときも静的ランタイムでそろえる。
- 常駐（launcher・server・ui）は昇格させない。配信ビルドの ui.exe だけが uiAccess のマニフェストを持つ（`crates/ui/build.rs`、`KUZUKEY_SIGN=1` のとき）。署名して Program Files に置かないと起動できないので、launcher は ShellExecute で起動する。開発ビルドは UIAccess なしで動く（昇格して起動したときは `uiaccess.rs` が得る）。
- client の DLL はエクスプローラーなど全アプリに読み込まれる。`panic!`・`todo!`・`unwrap` の失敗はデスクトップ全体を巻き込むので、client 側ではエラーを戻り値で扱う（経緯は `crates/client/docs/memo.md`）。
- client（全アプリに読み込まれる DLL）は、ほかのプログラムを直接起動しない。AppContainer のアプリでは起動できず、昇格したアプリからは昇格して起動してしまうので、server に頼む（入力モードのアイコンのメニューから設定アプリを開く `OpenSettings`）。パイプはどのアプリからもつながるので、server は起動するパスや引数を受け取らない。
- IPC の契約（`crates/shared/*.proto` と名前付きパイプ `kuzukey_server_<セッション ID>` / `kuzukey_ui_<セッション ID>`。名前と接続は `shared::pipe`）を変えるときは、client・server・ui を同時に合わせる。別プロセスとして配布されるため、片側だけの変更は実行時にしか壊れない。
- 設定ファイルは `%APPDATA%\KuzuKey\settings.json`（`shared::AppConfig`）。項目を足すときは既存ファイルが読めるよう既定値を持たせる。client（AppContainer のアプリでは settings.json を読めない）と server のどちらが設定を読むかを変える前に [docs/agents/settings-flow.md](docs/agents/settings-flow.md) を読む。
- 配布版のログは `shared::log`（`%APPDATA%\KuzuKey\logs`）に残す。残すエラーは `shared::log_error!`（client は `tracing::warn!`・`error!`）で書く。IME なので、入力した文字や変換候補を本文に引用符なしで入れない（引用符の中は伏せ、panic は場所だけを書く）。昇格しているプロセスでは書かない。
- このリポジトリのリリースの X 告知は日本語で書く。
- 取り込み元のライセンス表示（`LICENSE`、`NOTICE.md`）は残す。名前は KuzuKey に改めてあり（azooKey の作者の許諾により azooKey の名前は使わない）、識別子・パス・CLSID・パイプ名を変えると既存インストールの登録と設定が引き継がれないので、変えるときは影響をまとめて扱う。
- 動作確認で IME を `regsvr32` 登録するのは仮想マシンなど専用環境で行う。

## engine/

- `engine/` は AzooKeyKanaKanjiConverter の subtree。本家を取り込む前に [docs/agents/engine-update.md](docs/agents/engine-update.md) を読む。
- `engine/rust/` はエンジンの Rust 移植で、ルートとは別の Cargo workspace（`app/` はさらに別）。確かめるときは `engine/rust` で `cargo test`。守る挙動は `engine/rust/RULES.md`、方針は `DECISIONS.md`。lint で `unsafe`・`unwrap`・`panic` を禁じているのは server に組み込む前提のため。
