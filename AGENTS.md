# AGENTS.md

KuzuKey は azooKey-Windows（取り込み元コミットは `NOTICE.md`）を出発点にした Windows 向け日本語 IME です。全体の構成は [DESIGN.md](DESIGN.md)、利用者向けの導入・ビルド手順は [README.md](README.md) を参照してください。

## 構成

- `crates/client`: TSF テキストサービス（`kuzukey_windows.dll`）。x64 と x86（`i686-pc-windows-msvc`）の両方でビルドされる。
- `crates/server`: 変換サーバー（`kuzukey-server.exe`）。`engine/rust` の変換エンジン（Rust 移植）を path 依存で直接呼ぶ。辞書は exe の隣の `Dictionary`・`EmojiDictionary`。Zenzai は feature `zenzai-cpu` のときだけ有効（全体ビルドが付ける。`cargo build -p kuzukey-server` だけなら既定で無効）。モデルは exe の隣の `zenz.gguf`（`cargo make fetch_zenz` が固定リビジョン・SHA-256 つきで `target/zenz` に取り、`build/` へ置く）。上流の llama.cpp が読めない GGUF は、`engine/rust` が読み込み時にメタデータを読み替えて読む（ADR-030）。
- `crates/ui`: 候補ウィンドウ・入力モード表示（`ui.exe`。tao + wry の WebView2 で HTML を描く）。フォントは exe の隣の `fonts`（IBM Plex Sans JP、`cargo make fetch_fonts` が固定版・SHA-256 つきで `target/fonts` に取り、`build/fonts` へ置く）を独自スキーム `kuzukey://` で渡し、設定の `appearance`（`font_family`・`font_size`）は候補を出すたびに読み直す。
- `frontend` の配色は `src/index.css` が正本で、タイトルバーの色（`src-tauri/src/lib.rs` の `window_colors`）は `--background`・`--foreground` と同じ値にそろえる。
- `crates/launcher`: 引数なしはログオンタスク「KuzuKey Startup」（昇格しない。Users）が起動し、server と ui を起動する。`--update` はタスク「KuzuKey Update」（昇格。Administrators）が起動し、自動アップデート（`src/update`）だけを担う（`%APPDATA%` には書かない。読むのは設定の `update.auto_update` だけ）: 動いている間は 1 日 1 回 `latest.json` を確かめて、インストーラーを `%ProgramFiles%\KuzuKey\Update` へ取得・検証し（SHA-256、Authenticode の署名者、製品名と製品版）、次のサインインで静かに実行する（`/KUZUKEYUPDATE`。インストーラーはファイルを入れ替える間 mutex `Global\KuzuKeySetup` を持ち、常駐側の launcher はそれが無くなるまで起動を待つ）。昇格していて、インストール先から動いているときだけ働く。利用者が書ける場所に取得物と状態を置かず、client の DLL には処理を入れない。版の正本は `frontend/src-tauri/tauri.conf.json`（launcher の `build.rs` が埋め込む。`x.y.z` のみ）。試験用の feature `update-test` を付けたときだけ、`KUZUKEY_UPDATE_BASE_URL` と `KUZUKEY_UPDATE_ALLOW_UNSIGNED=1` が効く。
- `crates/shared`: gRPC 定義（`service.proto`、`window.proto`）と設定 `AppConfig`。
- `frontend`: Tauri 2 製の設定アプリ。`installer`: Inno Setup スクリプト。導入先は `%ProgramFiles%\KuzuKey` に固定する（更新タスクが昇格して起動し、ui.exe の uiAccess もここでだけ効くので、利用者が書ける場所に置かない。別の場所に導入する指定は中止し、旧版の `%APPDATA%\KuzuKey` に入れた本体は導入時に消して利用者データだけ残す）。設定アプリは Tauri のセットアップを作らず（`--no-bundle`）、`kuzukey-settings.exe` として Inno が同じ場所に入れる（昇格して別のセットアップを走らせない）。同梱物は `shared::install_dir()` から読む。

## コマンド

- 全体ビルド: `cargo make build --debug` または `--release`（どちらか必須）。format → x64 → x86 → Tauri → Zenzai のモデル取得（`fetch_zenz`）・同梱フォントの取得（`fetch_fonts`）→ `build/` へ集約（先に `build/` を消す）→ インストーラーの順で動く。cargo-make、Node.js、Inno Setup 6、CMake、LLVM（`libclang`）、`rustup target add i686-pc-windows-msvc` が要る（protoc は `crates/shared` が同梱版を使う）。辞書は `engine/` のサブモジュールから `build/` へコピーする。手順の正本は `.github/workflows/actions.yml`。Inno Setup が PATH に無いときは環境変数 `ISCC` か既定の導入先から探す。
- Rust だけを確かめるなら `cargo build -p <crate>` で足りる。整形は `cargo fmt`（全体ビルドでも走る）。
- CI は push と PR で Windows ランナーの全体ビルドを行う。
- 依存は Dependabot（`.github/dependabot.yml`、npm・Cargo・Actions を週次）が更新し、`dependabot-auto-merge.yml` が依存ファイルだけの差分で CI が通ったものをマージする（`engine/` と `release.yml` に触れる PR は手動）。Tauri は npm の `@tauri-apps/*` と Cargo の `tauri*` の major.minor がそろわないとビルドできないので、手で上げるときも両方を同時に合わせる。
- 配信用の署名: 版タグ `v<主>.<副>.<パッチ>` の push で `.github/workflows/release.yml` が動き、Sigilune（Certum SimplySign のクラウド鍵）で署名したインストーラーを作る。環境変数 `KUZUKEY_SIGN=1` のとき `cargo make build --release` が署名する（build/ の exe・dll・ps1 は `sign_binaries`、インストーラーは Inno の `/DSign`）。Secrets（`SIGILUNE_EMAIL`・`SIGILUNE_TOTP_URI`・`CLOUDFLARE_API_TOKEN`）は版タグだけを許可した Environment `release` に置く。ローカルの通常ビルドは署名しない。
- 配信は Cloudflare R2（`https://kuzukey.kagayoi.com`）。`release.yml` が `scripts/Publish-R2.ps1` で版付きのインストーラーと `.sha256` を置いてから `latest.json` を更新する。自動アップデートはこの 3 つの形に依存するので、変えるときは launcher の `src/update/feed.rs` も合わせる。

## 守ること

- 常駐（launcher・server・ui）は昇格させない。配信ビルドの ui.exe だけが uiAccess のマニフェストを持つ（`crates/ui/build.rs`、`KUZUKEY_SIGN=1` のとき）。署名して Program Files に置かないと起動できないので、launcher は ShellExecute で起動する。開発ビルドは UIAccess なしで動く（昇格して起動したときは `uiaccess.rs` が得る）。
- client の DLL はエクスプローラーなど全アプリに読み込まれる。`panic!`・`todo!`・`unwrap` の失敗はデスクトップ全体を巻き込むので、client 側ではエラーを戻り値で扱う（経緯は `crates/client/docs/memo.md`）。
- IPC の契約（`crates/shared/*.proto` と名前付きパイプ `kuzukey_server_<セッション ID>` / `kuzukey_ui_<セッション ID>`。名前と接続は `shared::pipe`）を変えるときは、client・server・ui を同時に合わせる。別々のプロセスとして配布されるため、片側だけの変更は実行時にしか壊れない。
- 設定ファイルは `%APPDATA%\KuzuKey\settings.json`（`shared::AppConfig`）。項目を足すときは既存ファイルが読めるよう既定値を持たせる。client のキー設定（`keys`）とライブ変換（`input.live_conversion`）は、`crates/client/src/engine/settings.rs` が server に `GetClientConfig` で尋ねて受け取る（AppContainer のアプリは settings.json を読めないため。結果は 2 秒使い回し、尋ねられなければ `keymap.rs` が読むだけでファイルを読み、読めなければ既定値）。学習（`learning.enable`）とユーザー辞書（`%APPDATA%\KuzuKey\user_dictionary.json`、`shared::user_dictionary`）は server が読む（client の確定時に、確定した候補の文字列を `ShrinkText`・`ClearText` で server に伝え、server が学習する。履歴は `%APPDATA%\KuzuKey\learning`）。
- 取り込み元のライセンス表示（`LICENSE`、`NOTICE.md`）は残す。名前は KuzuKey に改めてあり（azooKey の作者の許諾により、azooKey の名前は使わない）、識別子・パス・CLSID・パイプ名を変えると既存インストールの登録と設定が引き継がれなくなるので、変えるときは影響をまとめて扱う。
- 動作確認で IME を `regsvr32` 登録するのは仮想マシンなど専用環境で行う。

## engine/ の更新

- `engine/` は AzooKeyKanaKanjiConverter（https://github.com/azooKey/AzooKeyKanaKanjiConverter）の subtree で、取り込み済みの最後のコミットは `6da8174`。
- 本家の更新を取り込むには `git subtree pull --prefix=engine https://github.com/azooKey/AzooKeyKanaKanjiConverter.git main`（`git merge -Xsubtree=engine/` と同じ）。取り込んだら `engine/rust/MAP.md` の対象コミットを更新し、Swift の変更に当たる Rust の単位とテストを見直す（`rust-anything map` が、移植後に元が変わった単位を出す）。
- `engine/rust/` はエンジンの Rust 移植で、ルートとは別の Cargo workspace（`app/` はさらに別）。確かめるときは `engine/rust` で `cargo test` を流す。移植で守る挙動は `engine/rust/RULES.md`、方針は `DECISIONS.md` にある。lint で `unsafe`・`unwrap`・`panic` を禁じているのは server に組み込む前提のため。
- `engine/rust/` は本家に無いので、取り込みでは衝突しない。辞書の submodule（`engine/Sources/.../azooKey_*_storage`）は、ルートの `.gitmodules` に載せてある。
