# 自動アップデートと配信

- `crates/launcher --update` はタスク「KuzuKey Update」（昇格。Administrators）が起動し、自動アップデート（`src/update`）だけを担う。`%APPDATA%` には書かず、読むのは設定の `update.auto_update` だけ。昇格していて、インストール先から動いているときだけ働く。
- 動いている間は 1 日 1 回 `latest.json` を確かめ、インストーラーを `%ProgramFiles%\KuzuKey\Update` へ取得・検証し（SHA-256、Authenticode の署名者、製品名と製品版）、次のサインインで静かに実行する（`/KUZUKEYUPDATE`）。インストーラーはファイルを入れ替える間 mutex `Global\KuzuKeySetup` を持ち、常駐側の launcher はそれが無くなるまで起動を待つ。
- 利用者が書ける場所に取得物と状態を置かず、client の DLL には処理を入れない（昇格した処理を利用者が書き換えられないようにするため）。
- 版の正本は `frontend/src-tauri/tauri.conf.json`（launcher の `build.rs` が埋め込む。`x.y.z` のみ）。
- 試験用の feature `update-test` を付けたときだけ、`KUZUKEY_UPDATE_BASE_URL` と `KUZUKEY_UPDATE_ALLOW_UNSIGNED=1` が効く。
- 配信は Cloudflare R2（`https://kuzukey.kagayoi.com`）。`release.yml` が `scripts/Publish-R2.ps1` で版付きのインストーラーと `.sha256` を置いてから `latest.json` を更新する。自動アップデートはこの 3 つの形に依存するので、変えるときは launcher の `src/update/feed.rs` も合わせる。
