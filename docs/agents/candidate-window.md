# 候補ウィンドウの見た目と語釈

## 見た目

- フォントは exe の隣の `fonts`（`cargo make fetch_fonts` が固定版・SHA-256 つきで取得）を独自スキーム `kuzukey://` で渡す。設定の `appearance` は候補を出すたびに読み直す。
- 2 つのページ（候補ウィンドウ・入力モード表示）に共通の書体・外枠・テーマ反映は `crates/ui/src/base.css`・`appearance.js`、配色（`--kz-*`）は `palette.css` に置く。`palette.css` は設定アプリの「外観」の見本も読むので、変えたら両方の表示を確かめる。

## 位置

- ui は物理 px で窓を置く。拡大率に対応していないアプリは拡大前の座標を返すので、client が `text_rect`（`crates/client/src/tsf/edit_session.rs`）で物理 px に直してから `SetWindowPosition` で渡す。`GetTextExt` の値をそのまま送ると、候補ウィンドウが左上にずれて文字に重なる。

## 一覧を広げた表示

- 広げているかは client（`Composition.expanded`）が決め、`SetSelectionRequest.expanded` で選択と一緒に渡す。ui は選択中のページを含む最大 4 列（`candidate.rs` の `COLUMNS`）を並べるだけにする。列は 1 ページ（`shared::CANDIDATE_PAGE_SIZE` 件）で、番号を出すのは選択中の列だけ。
- 広げたままにする操作は `ClientAction::keeps_expanded_list`、文節の変換で一覧を開いたままにする操作は `ClauseEdit::keeps_list_open` が決める。候補を選ぶ操作を足すときは両方を見直す。漏れると、操作のたびに一覧が 1 列に戻るか、選択が外れる。
- 修飾キーなしの左右キーは、候補を選んでいる間だけテンプレートより優先して一覧に使う。利用者向けのキーの説明は `docs/settings.md` の「入力中と変換中のキー」にあるので、動きを変えたら合わせる。

## 予測候補

- 一覧の先頭 `ComposingText.prediction_count` 件が予測で、入力中に表示する候補はそのすぐ後。client は `Candidates::live_index()` を「表示中の候補」にする（0 番目を前提にしない）。server は予測を `Engine.predictions` に別に持ち、学習と忘却の index は予測の数を引いて `last_candidates` を引く。
- 予測を付けるのは打鍵の応答（`append_text`・`remove_text`・`move_cursor`・`shrink_text`）だけ。更新後も古い DLL が各アプリに残るので、`SetContextRequest.predictions` を送った client の入力にだけ付ける。
- 辞書の予測はエンジンの `request_word_predictions`（`engine/rust/DECISIONS.md` の ADR-046）、入力の履歴は `crates/server/src/history.rs`。

## 校正支援の説明

- 校正支援が足した候補には、行の右に説明（「ら抜きの訂正」）を `span.note` で添える。server が `Suggestion.note`（文節変換では `EditClausesResponse.notes`）で返し、client が `SetCandidateRequest.notes` で渡す。ui は判定せず、文字列を `textContent` で出すだけにする。
- 語釈・学習済みの×と同じ行に並ぶので、`span.note` と `span.width` は隣り合うとき `margin-left` を詰める。

## 語釈

- ui が exe の隣の `Gloss\gloss.bin` を候補の表記と読みで引く（`crates/ui/src/glossary.rs`）。ui に常駐させるのは索引とキーだけで、値は引くたびにファイルから読む（全体を持つと約 60MB になる）。ファイルが無い・壊れているときは語釈だけを出さず、候補の表示は続ける。
- 読みは、server の `Suggestion.reading`（文節変換では `Clause.reading`）から client が `SetCandidateRequest.readings` で渡す。同じ表記の別の語の語釈を取り違えないため。
- 活用した形・助詞つきの形は、表記のままで見つからないときに見出しの形へ戻して引く（`crates/gloss/src/deinflect.rs`）。
- 出典は Wiktionary・日本語 WordNet・Wikipedia の順で、前のものに無い語だけを後のもので補う。3 つのどれにも無い語や読みの一部は、最後に AI が書いた `crates/gloss/data/supplement.tsv`（`表記<TAB>読み<TAB>品詞<TAB>語釈`）で補う。確信の無い語は書かずに空ける。かなの項目の語義は、見出しごとの漢字表記（`【書く・描く】`）を見て、合う漢字の項目へ移す（`crates/gloss/src/wikitext.rs`）。
- データは CC BY-SA 4.0（日本語 WordNet の部分は NICT のライセンス）なので、`NOTICE.md` の表示と、同梱する `Gloss\LICENSE.txt` を残す。
- ファイルの形式は `crates/gloss/src/lib.rs` の冒頭が正本。形式を変えるときは `gloss-build`（feature `build`）と読み込みを同時に合わせる。
- データの取得・変換（`cargo make fetch_gloss`）とダンプの更新は [build-and-release.md](build-and-release.md) を読む。
