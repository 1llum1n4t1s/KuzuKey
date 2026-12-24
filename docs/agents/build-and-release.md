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

## 順序・道具・CI・署名

- 全体ビルド `cargo make build [--release]`（引数を省くとデバッグビルド）は format → x64 → x86 → Tauri → Zenzai のモデル取得（`fetch_zenz`）・同梱フォントの取得（`fetch_fonts`）・語釈ファイルの作成（`fetch_gloss`。Wiktionary 日本語版のダンプと日本語 WordNet を SHA-256 で固定して取得し、抽出済みの Wikipedia の書き出し `crates/gloss/data/wikipedia.tsv.bz2`、AI が書いた `supplement.tsv` と合わせて、`crates/gloss` の `gloss-build` で `target/gloss/gloss.bin` に変換する。Wikimedia は古いダンプを消すので、取得に失敗したら `Makefile.toml` の日付と SHA-256 を新しいダンプへ更新し、`NOTICE.md` の日付も合わせる）・変換辞書の作成（`fetch_dictionary`。`scripts/Build-Dictionary.ps1` が Mozc の辞書をコミットと SHA-256 で固定して取得し、サブモジュールの辞書と `crates/dictionary/data` の表（`affinity.bin`・`words.bin` と、英単語・ゲームタイトルなどの `.tsv`）を合わせて `target/dictionary` に作る。作る元が同じなら何もしない）→ `build/` へ集約（先に `build/` を消す）→ インストーラーの順で動く。絵文字辞書は `engine/` のサブモジュールから server が読む 1 ファイルだけを（版を変えるときは `Makefile.toml` と `crates/server/src/engine.rs` のファイル名をそろえる）、変換辞書は `target/dictionary` から `build/` へコピーする。
- 語釈の `crates/gloss/data/wikipedia.tsv.bz2`（変換辞書にある語の記事の導入の段落）は、ダンプ（`jawiki-<日付>-pages-articles.xml.bz2`、約 4.8 GB）が大きいので全体ビルドでは作らない。`crates/gloss/src/wikipedia.rs`（`wikitext.rs` の、そこから使う `POINTS_ELSEWHERE`・`plain`・`render` などを含む）かダンプか変換辞書の Mozc のコミットを変えたときだけ、`cargo run --release -p gloss --features build --bin gloss-build -- wikipedia <ダンプ> target/dictionary-source/src/data/dictionary_oss crates/gloss/data/wikipedia.tsv.bz2` で作り直す（ダンプの日付は `gloss-build.rs` の `WIKIPEDIA_DATE` と `NOTICE.md` に合わせる。bzip2 の展開が主で、約 15 分）。ダンプは `target/gloss-dump` に置き（リポジトリには入れない）、`https://dumps.wikimedia.org/jawiki/<日付>/jawiki-<日付>-pages-articles.xml.bz2` から取って、同じ場所の `dumpstatus.json` の `md5` と照合する。現在のもの: `20261201`、4,810,201,621 バイト、MD5 `ec37677776ab63b2b2f398a55dda36fd`、SHA-256 `DB4BDCF6F84D3C5664A51C941640B7FBB61C6FB99D92AA1F392107D485EDADEA`。作り直すと導入の長さの分布（文字数で切る前の百分位）が出るので、`wikipedia.rs` の `MAX_LEAD_CHARS`（現在 900。2026-12 の測定で、変換辞書にある語の記事の約 99% が収まる）を見直す目安にする。
- 必要なもの: cargo-make、PowerShell 7（`pwsh`。`Makefile.toml` のスクリプトを実行する）、Node.js 22.22 以降（react-router が要求する）、Inno Setup 7、CMake、LLVM（`libclang`）、`rustup target add i686-pc-windows-msvc`（protoc は `crates/shared` が同梱版を使う）。Inno Setup が PATH に無いときは環境変数 `ISCC` か既定の導入先（7、次に 6）から探す。
- CI（`actions.yml`・`release.yml`）は、Node.js を `actions/setup-node` の `lts/*` でそろえ、PowerShell 7・CMake・LLVM・Inno Setup・cargo-make を `scripts/Install-BuildTools.ps1` が版と SHA-256 を固定して展開する（導入はしない）。版を上げるときはこのスクリプトの URL と SHA-256 を同時に変える。Rust はランナーの版を使う。インストールされた PC で動く `installer/*.ps1` と `powershell.exe` の呼び出しは、Windows PowerShell 5.1 のまま（配布先に `pwsh` は無い）。
- CI のキャッシュ: `actions.yml` の `build` job が main の run で `target` と Cargo の取得分を `actions/cache` に保存し、`release.yml` は復元だけする（`rust-cache` は workspace の中の path 依存の成果物を保存せず、llama.cpp が残らないので `build` job では使わない）。版タグの run は main のキャッシュしか読めず、キャッシュは 7 日使われないと消えるので、リリース前に main で `actions.yml` を手動で動かす（動かさなくてもビルドは通るが、llama.cpp から作り直して長くなる）。path 依存の `third_party/` はキャッシュがあっても更新時刻で作り直されるため、両 workflow が更新時刻を過去にそろえ、中身の違いは `third_party/**` と `scripts/Install-BuildTools.ps1` のハッシュを、部分一致の復元にも効く位置の key に入れて分ける。部分一致で復元して保存するたびに古い依存の成果物がたまるので、キャッシュが大きくなったら両 workflow の key の `cargo-v1-` の番号を上げる。
- 依存は Dependabot（`.github/dependabot.yml`、npm・Cargo・Actions を週次）が更新し、`dependabot-auto-merge.yml` が依存ファイルだけの差分で CI が通ったものをマージする（`engine/`・`prototypes/`・`crates/dictionary/scripts/`・`release.yml` に触れる PR は手動。後ろの 2 つのフォルダーの `prototypes/lexicon-builder` と `english-readings` は独立した lock を持ち、CI がビルドしないため）。`prototypes/lexicon-builder` は、日本語版 Wikipedia のダンプから分野ごとの追加辞書を作り、その効果を測る試作のコマンドで、配布物には入らない。Tauri は npm の `@tauri-apps/*` と Cargo の `tauri*` の major.minor がそろわないとビルドできないので、手で上げるときも両方を同時に合わせる。
- インストーラーは、旧版が `%APPDATA%\KuzuKey` に置いた本体を導入時に消し、利用者データだけを残す。
- 署名: 版タグ `v<主>.<副>.<パッチ>` の push で `.github/workflows/release.yml` が動き、Sigilune（Certum SimplySign のクラウド鍵）で署名したインストーラーを作る（Action は移動タグ `v1` で参照するので、Sigilune の v1 系の更新は次のリリースから自動で入る）。環境変数 `KUZUKEY_SIGN=1` のとき署名する（build/ の exe・dll・ps1 は `sign_binaries`、インストーラーは Inno の `/DSign`）。`release.yml` は秘密値の無い step でコンパイルと取得を済ませ、署名の step では `post_build`・`sign_binaries`・`build_installer` だけを動かすので、`Makefile.toml` の `build` にタスクを足すときは `release.yml` にも足す。Secrets（`SIGILUNE_EMAIL`・`SIGILUNE_TOTP_URI`・`CLOUDFLARE_API_TOKEN`）は版タグだけを許可した Environment `release` に置く。ローカルの通常ビルドは署名しない。
- 辞書の元データ: JMdict と JMnedict は定期的な更新が利用条件なので、リリースの前に `crates/dictionary/data/README.md` の「EDRDG のデータの更新」を確かめる。
