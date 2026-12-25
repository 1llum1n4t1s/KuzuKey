# 自動アップデートと配信

- `crates/launcher --update` はタスク「KuzuKey Update」（昇格。Administrators）が起動し、自動アップデート（`src/update`）だけを担う。`%APPDATA%` には書かず、読むのは設定の `update.auto_update` だけ。設定ファイルがあるのに読めない（I/O エラー）ときは切っているかもしれないので、取得済みの版を適用も破棄もせず、確認もせずにやり直す（読めない状態が続く間、更新は止まる）。`state.json` を読めないときも同じく何も変えない（「今すぐ更新」は失敗）。昇格していて、インストール先から動いているときだけ働く。
- サインインの直後（前の確認からの間隔は見ない。つながらなければ間を空けてやり直す）と、動いている間は 1 日 1 回 `latest.json` を確かめ、インストーラーを `%ProgramFiles%\KuzuKey\Update` へ取得・検証し（SHA-256、Authenticode の署名者、製品名と製品版）、次のサインインで静かに実行する（`/KUZUKEYUPDATE`）。インストーラーはファイルを入れ替える間 mutex `Global\KuzuKeySetup` を持ち、常駐側の launcher はそれが無くなるまで起動を待つ。
- 利用者が書ける場所に取得物と状態を置かず、client の DLL には処理を入れない（昇格した処理を利用者が書き換えられないようにするため）。
- 開いていた設定アプリをインストーラーが終了したときは、導入先に `reopen-settings` を書く。常駐の launcher は、それが書かれて 2 分以内の起動なら `kuzukey-settings.exe --updated` を開く（昇格したインストーラーから直接起動せず、利用者の `%APPDATA%` にも書かないため）。
- 版の正本は `frontend/src-tauri/tauri.conf.json`（launcher の `build.rs` が埋め込む。`x.y.z` のみ）。
- 試験用の feature `update-test` を付けたときだけ、`KUZUKEY_UPDATE_BASE_URL` と `KUZUKEY_UPDATE_ALLOW_UNSIGNED=1` が効く。
- 配信は Cloudflare R2（`https://kuzukey.kagayoi.com`）。`release.yml` が `scripts/Publish-R2.ps1` で版付きのインストーラーと `.sha256` を置いてから `latest.json` を更新する。自動アップデートはこの 3 つの形に依存するので、変えるときは `crates/update-feed` の `feed.rs` も合わせる。
- R2 は無料枠 10 GB に収めるため、`Publish-R2.ps1` が配信の最後に旧版を清掃し、今回の版と直前の 1 版だけを残す。公開 `latest.json` が今回の版を指し、参照先が R2 に在るときだけ実行し、取得不可・形式不正・アップロード失敗では消さない（清掃の失敗は警告）。消すのは `<ver>/kuzukey-setup-<ver>.exe(.sha256)` の形のキーだけ。
- 版の確認（`latest.json` の取得と解析）は `crates/update-feed` に置き、launcher と設定アプリの「アップデート確認」で共有する。設定アプリは昇格しないので、自分では確認だけを行う。適用してよい版の判定（途中で失敗した導入で、記録の版が自分の版と違うか読めないときは今の版も入れ直す）も `installed.rs` で共有し、設定アプリは導入していない開発実行では今の版を勧めない。
- 「今すぐ更新」は、設定アプリが導入先の `launcher.exe --update-now` を管理者として起動する（UAC）。取得・検証・適用は自動アップデートと同じ処理で、本人の操作なので `update.auto_update`・1 日 1 回の間隔・失敗した版の記録は見ない（失敗の記録は同じように残す）。`Global\KuzuKeySetup` がある間は断る。前の適用の記録（`Applying`）は管理者の更新タスクが動くまで残ることがあるので、起動時と同じ判定でここでも決着させる（入っていなければ、起動から 10 分は実行中とみなして断る）。引数はこれだけで、配信元・版・パスは受け取らない。常駐の `--update` は同じセッションで mutex を持ち続けるので使わず、置き場のロックで重ならないようにする。結果は終了コードで返す（`crates/update-feed` の `manual.rs`）。
