# ビルド・依存更新・署名

- 全体ビルド `cargo make build --debug|--release` は format → x64 → x86 → Tauri → Zenzai のモデル取得（`fetch_zenz`）・同梱フォントの取得（`fetch_fonts`）→ `build/` へ集約（先に `build/` を消す）→ インストーラーの順で動く。辞書は `engine/` のサブモジュールから `build/` へコピーする。
- 必要なもの: cargo-make、Node.js 22.22 以降（react-router が要求する）、Inno Setup 6.7 以降（`installer/CodeDependencies.iss` が要求する）、CMake、LLVM（`libclang`）、`rustup target add i686-pc-windows-msvc`（protoc は `crates/shared` が同梱版を使う）。Inno Setup が PATH に無いときは環境変数 `ISCC` か既定の導入先から探す。
- 依存は Dependabot（`.github/dependabot.yml`、npm・Cargo・Actions を週次）が更新し、`dependabot-auto-merge.yml` が依存ファイルだけの差分で CI が通ったものをマージする（`engine/` と `release.yml` に触れる PR は手動）。Tauri は npm の `@tauri-apps/*` と Cargo の `tauri*` の major.minor がそろわないとビルドできないので、手で上げるときも両方を同時に合わせる。
- 署名: 版タグ `v<主>.<副>.<パッチ>` の push で `.github/workflows/release.yml` が動き、Sigilune（Certum SimplySign のクラウド鍵）で署名したインストーラーを作る。環境変数 `KUZUKEY_SIGN=1` のとき `cargo make build --release` が署名する（build/ の exe・dll・ps1 は `sign_binaries`、インストーラーは Inno の `/DSign`）。Secrets（`SIGILUNE_EMAIL`・`SIGILUNE_TOTP_URI`・`CLOUDFLARE_API_TOKEN`）は版タグだけを許可した Environment `release` に置く。ローカルの通常ビルドは署名しない。
