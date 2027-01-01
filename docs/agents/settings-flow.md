# 設定の読み込みと client・server の分担

AppContainer のアプリに読み込まれた client は `%APPDATA%\KuzuKey\settings.json` を読めないため、client が使う設定は server に尋ねる。

- client のキー設定（`keys`）とライブ変換（`input.live_conversion`）は、`crates/client/src/engine/settings.rs` が server に `GetClientConfig` で尋ねる。結果は 2 秒使い回し、尋ねられなければファイル、読めなければ既定値を使う。server は、設定ファイルが無い・壊れているときは既定値を返し、あるのに読めないときはエラーを返す（既定値を返すと client がそれを使うので、尋ね直させる）。
- 同じ応答の `context_at_start` が true のとき（Zenzai を使わないとき）は、server が前後の文章を入力の始まりでしか使わない（直前に確定した文の続きかを確かめる。ADR-038）ので、client は入力を始めるときだけ文書から読んで `SetContext` を送る。尋ねられないときや項目の無い応答では毎回送る。読めないアプリでは空の文章を送る。候補に無い文字列（F6〜F10 の表示など）を確定したときは、`ClearTextRequest.unknown_text` で知らせ、server は前に確定した単語を続きに使わない。server はこの条件が切り替わったら、持っている文脈を空にする。
- 学習（`learning.enable`）とユーザー辞書（`shared::user_dictionary`）は server が読み、client は確定した候補を `ShrinkText`・`ClearText` で server に伝える。ユーザー辞書を書くのは設定アプリと server（他の PC との同期）で、どちらも `user-dictionary-sync` の `store` を通す（[docs/agents/dictionary-sync.md](dictionary-sync.md)）。同期の設定（`dictionary_sync`）は server だけが読み、client は使わない。
- server が `settings.json` かユーザー辞書を一時的に読めなかったとき（ほかのプロセスが掴んでいるなど。無いファイルと壊れた内容は除く）は、今の状態を変えず、同期のスレッドが後で読み直す。起動から設定を一度も読めていない間は、学習も履歴の記録もしない（オフにした利用者の入力を残さないため）。
- アプリごとの最初の入力モード（`input.initial_mode`・`input.app_modes`）は、client が `GetClientConfig` に exe 名を渡して server に判定させ、プロセスで最初に server から設定を受け取れたときだけ使う（以後は利用者が切り替えたモードを保つため）。
- 打ち間違いの補正（`input.typo_correction`、`crates/server/src/typo.rs`・`engine/correction.rs`）は server だけが持つ。読みにアルファベットが残る入力は直した読みの変換を先頭にし（2 か所までは 1 か所ずつ直す）、全部かなになる入力は、打ったとおりの変換の 1 字あたりの点が悪いときだけ、点のいちばん悪い語の前後の打鍵を 1 か所直した読みを、その周りだけ変換して比べる（`typo::Tuning` の閾値）。採った直し方は、前の打鍵が変わらない間は後の打鍵にも当てる。点数の差では、直した読みの側に学習を使わず（`ignore_learning_memory`）、打ったとおりの側にだけ使う。学習の加点は閾値より大きく、よく使う語があると正しい入力まで直すため。閾値（`Tuning::default`。読み 1 字あたり +3 点の長さ補正、1 字あたり -3.5 点より悪いときだけ探す、差 9 点以上で採り 12 点以上で先頭、採った直し方は 6 点以上の間続ける、1 打の探索は 24 変換か 40 ms まで）は `crates/server/tests/typo_measure.rs`（AJIMEE-Bench と日常の読みを正しい入力と壊した入力にして測る。`#[ignore]` で `cargo test --release -p kuzukey-server --test typo_measure -- --ignored --nocapture`）で、正しい入力の先頭が変わらないことを優先して決めた。変換の順位や辞書を変えたら測り直す。
- 変換候補の文字の種類と文字セット（`candidates`、`crates/server/src/engine/kinds.rs`・`charset.rs`）も server だけが持つ。候補の数字の幅（`candidates.number_width`。`half` なら全角で打っても候補は半角。打った読みの表示は打った幅のままで、数字だけの候補には全角も後ろに並べる）は `digits::Widths` が使う。
- 予測候補（`candidates.prediction`）も server だけが持つ。
- ニューラル変換（`zenzai.enable`）は server が読み、有効ならモデルを取得する。エンジンは、有効でモデルがそろっているときだけ使い（`Engine::uses_zenzai`）、取得が終わると読み直す。設定アプリは状態を `GetNeuralModelStatus` で尋ねる。
- 言い換え（`rewrite.enable`）は server が読み、オンならモデルを取得する（`UpdateConfig` で読み直す）。client は `GetClientConfig` の `rewrite`（オン・検証済みのモデルあり・CPU 対応）が false なら、言い換えのキーをアプリに通す。言い換えのキー（`keys.rewrite`）は client のキー設定の一部。設定アプリは状態を `GetRewriteStatus` で尋ねる。選択の上の「言い換え」ボタン（`rewrite.selection_button`。無ければオン）は、server が `GetClientConfig` の `rewrite_button`（言い換えが使えて、かつオン）にまとめて返す。ボタンの配色に使うテーマの名前（`appearance.theme`）と、日本語の文章の翻訳先（`rewrite.translate_to`。無い・知らない値は英語）も、同じ応答の `theme`・`translate_to` で返す（client は AppContainer で `settings.json` を読めないため）。
- パスワードの欄など、残してはいけない入力かは client が入力欄から判定し、`SetContextRequest.private_input` で渡す。server はその入力を学習にも入力履歴にも残さない。
- 訂正の記録（`learning.record_corrections`、`crates/server/src/corrections.rs`・`engine/correction_records.rs`）も server だけが持つ。文節の変換は、始めたときの表示（`ClauseConversion.origin`）と、先に確定した文節も合わせた全体を比べる。前後の文章は、変換に使った `Engine::set_context` のもの（文節の変換は始めたとき）を `before`・`after` に残す。`private_input` の入力は残さず、「入力履歴の消去」で一緒に消す。
- 校正支援（`input.proofreading`、`crates/server/src/proofread.rs`）も server だけが持つ。直した候補に添える説明は、server が `Suggestion.note`・`EditClausesResponse.notes` で返し、client が `SetCandidateRequest.notes` で ui に渡す。

## 接続と入力の始まり

- client の接続は `IPCService::connected()`（`crates/client/src/engine/ipc_service.rs`）から得る。server と ui の両方に 300 ミリ秒以内につながらなければ諦め、次は 2 秒後以降のキー入力で試す。server が動いていなければ、その間のキーはアプリに通す（動いていて遅いだけのときは下の「応答を待つ間の入力」）。キーのたびに待つと、アプリごと反応しなくなるため。ただし入力中に接続が無くなったとき（接続はプロセスで共有するので、別の UI スレッドが捨てることがある）は、最初の 1 キーは入力を終えるのに使い、アプリに通さない。このときと、接続が無いまま言い換えをやめたとき（キー、フォーカス移動など）や、候補を出していた IME を終了するときは、ui にだけ合計 300 ミリ秒までつないで、残った候補ウィンドウを閉じる。
- つないだあとに server が終了しても、保存した接続は次のキーまで残る。キー処理（`handle_key`）が接続切れの失敗（`is_disconnected`。`Status` の `source` に tonic の通信のエラーがあるもの。server が返したエラーは含めない）を受けたら、`IPCService::discard()` で接続を捨てて 2 秒間隔の再接続に戻す（入力中は捨てない。失敗した呼び出しの中で始まった入力と、文書側の composition が残っている間も含む。確定・取り消し・フォーカス移動の後始末の IPC を、古い接続のまま失敗させて終えるため）。入力中でなく、文書をまだ書き換えていない失敗（`StartComposition` の最初の `ClearText` など）は、キーをアプリに通す。
- 応答を待つのは server が 3 秒、ui が 1 秒まで（設定の問い合わせは 300 ミリ秒、設定アプリを開くのは 1 秒）。期限が切れた相手には接続に印を付け、以後はその相手への呼び出しを待たずに期限切れにする（1 打鍵の待ちが重ならないように。短い期限の 2 つは印を付けない）。印の付いた接続は、入力していないときに捨てて 2 秒後以降につなぎ直す。
- 期限切れがエラーになった操作と、ほかの理由で失敗した入力を終える操作は、表示中の文字列を残して入力を終える（終える操作が失敗し続けると、どのキーも効かなくなるため）。記録だけにする呼び出し（ui の窓、確定後の `ClearText` など）は入力を続けるか、そのまま終える。打った文字をまだ文書に書いていなければ、アプリに通さず、次の入力としてためる（下）。server が後で処理した分は、次の入力の始まりの `ClearText` が消す。ほかのキーは使ったことにする。
- 応答を待つ間の入力（`crates/client/src/engine/pending.rs`）: 期限が切れたキーをアプリに通すと、CPU が混んでいるときに「arigatou」のようにローマ字のまま文書に入る。そのため、server が動いていて遅いだけの間（`IMEState::is_slow`。最初の期限切れから 30 秒）は、打った文字を入力中の文字列として手元にためて（`Composition::pending`）表示し、0.7 秒ごとと、Enter・変換などのキーのときに、`ClearText` からの送り直し（`ClientAction::Resend`）で変換の続きに戻る。送り直しは、入力の初めから全部を 1 回の `AppendText` で送る。server は 1 字ずつ打ったのと同じに扱う。待つのは打鍵の途中では短く（300 ミリ秒）、Enter・変換では 3 秒まで。Enter は 1 回目は待ち、戻れなければ 2 回目で表示のまま確定する。ためられるのは、入力の末尾に足す打鍵（途中のカーソル・文節の編集・再変換は、表示を残して終え、打った文字から新しくためる）。ほかのアプリに移っている間は送り直さない。
- `IMEState` は `try_lock` なので、接続や IPC の間は持たない。
- server は、engine を使う要求を受け付けた順に 1 つずつ行う。期限切れで client が見限った要求も、並んだ後は行う（確定の学習を失わず、後の要求に追い越されないように）。
- server の変換中の入力は全アプリで 1 つ。入力を始めるとき（`StartComposition`）に `ClearText` で前の入力を捨て、フォーカスが移っただけで入力中でなければ server には何も送らない。送ると、ほかのアプリの入力が消える。
- 確定・取り消しの後始末の IPC は、失敗してもログに残して続ける。途中で戻ると、終えた入力の状態が client に残る。
