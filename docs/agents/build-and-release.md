# ビルド・依存更新・署名

## 手元でのビルド

```powershell
git clone https://github.com/1llum1n4t1s/KuzuKey --recursive
cd KuzuKey
cargo install --force cargo-make
cd frontend
npm install
cd ..
cargo make build --release
```

`--release` を省くとデバッグビルドになる（`--debug` は指定できない）。成果物は `build` フォルダーに集まり、インストーラーは `build\kuzukey-setup.exe`。

## インストーラーを使わずに試す

`build\launcher.exe` を実行すると変換エンジンが起動する（開発ビルドの候補ウィンドウは、管理者権限で実行したときだけ UIAccess を持つ）。IME は管理者権限で登録する（解除は `/u` を追加する）。

```powershell
regsvr32.exe "path\to\build\kuzukey_windows.dll" /s
regsvr32.exe "path\to\build\x86\kuzukey_windows.dll" /s
```

- IME の異常で Windows が固まることがあるため、仮想マシンか専用の PC で確かめる。
- IME を使用中のアプリ（メモ帳など）を終了しないと、解除できないことがある。

## 順序・道具・署名

- 全体ビルド `cargo make build [--release]`（引数を省くとデバッグビルド）は format → server → client・launcher・ui（x64）→ client（x86）→ Tauri → 同梱フォントの取得（`fetch_fonts`）・語釈ファイルの作成（`fetch_gloss`。Wiktionary 日本語版のダンプと日本語 WordNet を SHA-256 で固定して取得し、抽出済みの Wikipedia の書き出し `crates/gloss/data/wikipedia.tsv.bz2`、AI が書いた `supplement.tsv` と合わせて、`crates/gloss` の `gloss-build` で `target/gloss/gloss.bin` に変換する。Wikimedia は古いダンプを消すので、取得に失敗したら `Makefile.toml` の日付と SHA-256 を新しいダンプへ更新し、`NOTICE.md` の日付も合わせる）・変換辞書の作成（`fetch_dictionary`。`scripts/Build-Dictionary.ps1` が Mozc の辞書をコミットと SHA-256 で固定して取得し、サブモジュールの辞書と `crates/dictionary/data` の表（`affinity.bin`・`words.bin` と、英単語・ゲームタイトルなどの `.tsv`）を合わせて `target/dictionary` に作る。作る元が同じなら何もしない）→ `build/` へ集約（先に `build/` を消す）→ インストーラーの順で動く。絵文字辞書は `engine/` のサブモジュールから server が読む 1 ファイルだけを（版を変えるときは `Makefile.toml` と `crates/server/src/engine.rs` のファイル名をそろえる）、変換辞書は `target/dictionary` から `build/` へコピーする。
- `target` は、依存や feature の組み合わせが変わるたびに増え、Cargo は古い出力を消さない。全体ビルドの最初に `scripts/Limit-Target.ps1`（`cargo make limit_target`）が、プロファイルごとに 40 GB を超えていれば古いものから 20 GB まで消す。テストだけを続けて流したときは、これを単独で動かす。`target/gloss-dump` などの取得したものは消さない。
- 言い換えの推論（`crates/rewrite` の feature `llama`）は、server の `zenzai` 系の feature が有効にする。言い換えとニューラル変換のモデルは、ビルドでは取得せず、同梱もしない（テストと測定に使うものは `cargo make fetch_model`）。
- 語釈の `crates/gloss/data/wikipedia.tsv.bz2` は全体ビルドでは作らない。作り直す条件と手順は [gloss-wikipedia.md](gloss-wikipedia.md)。
- 必要なもの: cargo-make、PowerShell 7（`pwsh`。`Makefile.toml` のスクリプトを実行する）、Node.js 22.22 以降（react-router が要求する）、Inno Setup 7、CMake、LLVM（`libclang`）、`rustup target add i686-pc-windows-msvc`（protoc は `crates/shared` が同梱版を使う）。Inno Setup が PATH に無いときは環境変数 `ISCC` か既定の導入先（7、次に 6）から探す。
- CI は PR と手動の起動だけで動き、版タグは `release.yml` がテストなしでビルド・署名・配信する。CI の道具・キャッシュ・署名を扱うときや、`Makefile.toml` の `build` のタスクや `post_build` のコピー対象を増やすときは [release-ci.md](release-ci.md) を読む。
- 依存は Dependabot（`.github/dependabot.yml`、npm・Cargo・Actions・辞書のサブモジュール・Swift の照合用ツールを週次）が更新し、`dependabot-auto-merge.yml` が依存ファイルだけの差分で CI が通ったものをマージする（`engine/`・`prototypes/`・`crates/dictionary/scripts/`・`release.yml`・`.github/actions/` に触れる PR は手動。`prototypes/lexicon-builder` と `english-readings` は独立した lock を持ち、CI がビルドしないため）。`prototypes/lexicon-builder` は、日本語版 Wikipedia のダンプから分野ごとの追加辞書を作り、その効果を測る試作のコマンドで、配布物には入らない。Tauri は npm の `@tauri-apps/*` と Cargo の `tauri*` の major.minor がそろわないとビルドできないので、手で上げるときも両方を同時に合わせる。
- インストーラーは、旧版が `%APPDATA%\KuzuKey` に置いた本体を導入時に消し、利用者データだけを残す。
- `crates/shared/Cargo.toml` の版と `installer/Installer.iss` の `MyAppVersion` が違うと、インストーラーのコンパイルが止まる（辞書などのフォルダー名がこの版で決まるため）。
- Google ドライブの同期: クライアントシークレットは環境変数 `KUZUKEY_GOOGLE_CLIENT_SECRET` をビルド時に埋める（`crates/google-drive` の `option_env!`）。無い（手元・CI の通常ビルド）と、設定アプリはログインのボタンを出さない。`release.yml` は server と設定アプリをコンパイルする job の `build-part` にだけ、GitHub の Secrets の同じ名前の値を渡す（署名の job はコンパイルしない）。値が空なら、ビルドの前に失敗する。配布物に入る値で、ログやリポジトリには書かない。
- 辞書の元データ: JMdict と JMnedict は定期的な更新が利用条件なので、リリースの前に `crates/dictionary/data/README.md` の「EDRDG のデータの更新」を確かめる。
