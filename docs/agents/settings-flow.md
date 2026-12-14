# 設定の読み込みと client・server の分担

AppContainer のアプリに読み込まれた client は `%APPDATA%\KuzuKey\settings.json` を読めないため、client が使う設定は server に尋ねる。

- client のキー設定（`keys`）とライブ変換（`input.live_conversion`）は、`crates/client/src/engine/settings.rs` が server に `GetClientConfig` で尋ねる。結果は 2 秒使い回し、尋ねられなければファイル、読めなければ既定値を使う。
- 同じ応答の `skip_context` が true のときは server が前後の文章を使わない（Zenzai を使わない）ので、client は文書から読まず `SetContext` も送らない。尋ねられないときや項目の無い応答では送る。server はこの条件が切り替わったら、持っている文脈を空にする。
- 学習（`learning.enable`）とユーザー辞書（`shared::user_dictionary`）は server が読み、client は確定した候補を `ShrinkText`・`ClearText` で server に伝える。
- アプリごとの最初の入力モード（`input.initial_mode`・`input.app_modes`）は、client が `GetClientConfig` に exe 名を渡して server に判定させ、プロセスで最初の有効化のときだけ使う。
- 打ち間違いの補正（`input.typo_correction`、`crates/server/src/typo.rs`）は server だけが持つ。
