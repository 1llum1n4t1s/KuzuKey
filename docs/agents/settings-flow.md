# 設定の読み込みと client・server の分担

AppContainer のアプリに読み込まれた client は `%APPDATA%\KuzuKey\settings.json` を読めないため、client が使う設定は server に尋ねる。

- client のキー設定（`keys`）とライブ変換（`input.live_conversion`）は、`crates/client/src/engine/settings.rs` が server に `GetClientConfig` で尋ねる。結果は 2 秒使い回し、尋ねられなければファイル、読めなければ既定値を使う。
- 同じ応答の `context_at_start` が true のとき（Zenzai を使わないとき）は、server が前後の文章を入力の始まりでしか使わない（直前に確定した文の続きかを確かめる。ADR-038）ので、client は入力を始めるときだけ文書から読んで `SetContext` を送る。尋ねられないときや項目の無い応答では毎回送る。読めないアプリでは空の文章を送る。候補に無い文字列（F6〜F10 の表示など）を確定したときは、`ClearTextRequest.unknown_text` で知らせ、server は前に確定した単語を続きに使わない。server はこの条件が切り替わったら、持っている文脈を空にする。
- 学習（`learning.enable`）とユーザー辞書（`shared::user_dictionary`）は server が読み、client は確定した候補を `ShrinkText`・`ClearText` で server に伝える。
- アプリごとの最初の入力モード（`input.initial_mode`・`input.app_modes`）は、client が `GetClientConfig` に exe 名を渡して server に判定させ、プロセスで最初の有効化のときだけ使う。
- 打ち間違いの補正（`input.typo_correction`、`crates/server/src/typo.rs`）は server だけが持つ。
- 変換候補の文字の種類と文字セット（`candidates`、`crates/server/src/engine/kinds.rs`・`charset.rs`）も server だけが持つ。
- 校正支援（`input.proofreading`、`crates/server/src/proofread.rs`）も server だけが持つ。直した候補に添える説明は、server が `Suggestion.note`・`EditClausesResponse.notes` で返し、client が `SetCandidateRequest.notes` で ui に渡す。
