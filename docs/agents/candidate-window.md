# 候補ウィンドウの見た目と語釈

## 見た目

- フォントは exe の隣の `fonts`（`cargo make fetch_fonts` が固定版・SHA-256 つきで取得）を独自スキーム `kuzukey://` で渡す。設定の `appearance` は候補を出すたびに読み直す。
- 2 つのページ（候補ウィンドウ・入力モード表示）に共通の書体・外枠・テーマ反映は `crates/ui/src/base.css`・`appearance.js`、配色（`--kz-*`）は `palette.css` に置く。`palette.css` は設定アプリの「外観」の見本も読むので、変えたら両方の表示を確かめる。

- リキッドグラス（`appearance.liquid_glass`）は、CSS の `backdrop-filter` では窓の後ろをぼかせないので、同じ窓の WebView の下に `CreateHostBackdropBrush` の面を敷く（`crates/ui/src/glass.rs`）。面の位置と角丸はページが `glassPanels()` で測って `resize`・`panels` で送り、CSS は `data-glass` のときだけ面を半透明にする。Windows 11 でない・「透明効果」がオフ・用意に失敗したときは `Surfaces::usable` が無効にし、不透明のまま出す。配色を足すときは、白い背景と暗い背景の上の両方で文字が読めるか確かめる（暗い配色は地を濃いめにしてある）。
- WebView2 の描画・browser プロセスが落ちたら、ui は終了せずに WebView を作り直す（`crates/ui/src/recovery.rs`。作るのは 60 秒に 3 回までで、打ち切った後も次に表示するときに上限内なら作り直す）。入力モード表示のページも読み込み後に `ready` を送り、最後の文字と外観を受け取り直す。設定が一時的に読めないときは、今の外観を保つ。

## 位置

- WebView2 はモニターの拡大率に Windows の「テキストのサイズ」も掛けて描くので、ui は窓の大きさ・位置・幅の上限にも同じ倍率を掛ける（入力モード表示の窓は変えない）。
- ui は物理 px で窓を置く。拡大率に対応していないアプリは拡大前の座標を返すので、client が `text_rect`（`crates/client/src/tsf/edit_session.rs`）で物理 px に直してから `SetWindowPosition` で渡す。`GetTextExt` の値をそのまま送ると、候補ウィンドウが左上にずれて文字に重なる。
- 語釈の面は候補によって出入りするので、左端と上下の側は面が出たときの大きさで決め、選択を動かしても一覧が動かないようにする。ページが `Resize` で増える分（`extraWidth`・`extraHeight`）を送り、`utils.rs` の `position_in` が `reserved` として使う。

- 言い換えの一覧（`SetPositionRequest.above`）は、選択した文章の上に出し、入らなければ下に出す。箱が出て伸びても側が入れ替わらないよう、最初に「今の高さと 案の箱の高さの上限（`ABOVE_RESERVED_HEIGHT`）の大きいほう」で側を決め（`utils.rs` の `opens_above`）、窓を隠すまで保つ。側を固定するのは、一覧の高さが届いてから（`CandidateState::settled`）。入力モード表示の位置は変えない。

## 行のクリック

- 行をクリックで選べるのは、`SetCandidateRequest.choice` がある一覧（言い換え）だけ。そのときだけ手のカーソルとホバーを出し、通常の変換の見た目と操作は変えない。
- 行は描き直すたびに作り直すので、`click` イベントでなく、押した行と離した行の添字を比べる。押し始めを無視する時間、番号の振り方、client への知らせ方は [rewrite-list-and-commit.md](../design/rewrite-list-and-commit.md) の「一覧と箱」。
- `SetCandidateRequest.detail` がある間は、一覧の右の面（`#gloss`）に語釈の代わりに言い換えの案を出す。語釈と違い、文章の長さに合わせて窓を伸ばし（上限は `max-height`）、`choice` がある一覧では語釈を引かない。案の改行はそのまま見せる（`white-space: pre-wrap`）。
- 同じ一覧を飛ばす早い戻り（`main.rs` の `SetCandidate`）より前で `choice` を更新する（同じ文をもう一度言い換えたときに、古い世代が残らないように）。

## 一覧を広げた表示

- クリックで選べる一覧（`choice` がある言い換えの一覧）は、件数が 5 を超えても全行を 1 ページに出す。以下は通常の候補の動き。
- 一覧の中で 2 ページ目以降（6 件目から）の候補を選ぶと広げ、1 ページ目に戻ると 1 列に畳む。広げているかは client（`Composition.expanded`）が決め、`SetSelectionRequest.expanded` で選択と一緒に渡す。ui は選択中のページを含む最大 4 列（`candidate.rs` の `COLUMNS`）を並べるだけにする。列は 1 ページ（`shared::CANDIDATE_PAGE_SIZE` 件）で、番号を出すのは選択中の列だけ。
- 一覧の中で選ぶ操作（広げてよい操作）は `ClientAction::keeps_expanded_list`、文節の変換で一覧を開いたままにする操作は `ClauseEdit::keeps_list_open` が決める。候補を選ぶ操作を足すときは両方を見直す。漏れると、6 件目以降でも一覧が 1 列に戻るか、選択が外れる。文節を移したときは、移った先で 6 件目以降を選んであっても 1 列で出す（続けて左右キーで文節を移れるように）。
- 修飾キーなしの左右キーは、一覧を広げている間だけテンプレートより優先して列の移動に使う。1 列の間はテンプレートの文節の操作。利用者向けのキーの説明は `docs/settings.md` の「入力中と変換中のキー」にあるので、動きを変えたら合わせる。

## 予測候補

- 一覧の先頭 `ComposingText.prediction_count` 件が予測で、入力中に表示する候補はそのすぐ後。client は `Candidates::live_index()` を「表示中の候補」にする（0 番目を前提にしない）。server は予測を `Engine.predictions` に別に持ち、学習と忘却の index は予測の数を引いて `last_candidates` を引く。
- 予測を付けるのは打鍵の応答（`append_text`・`remove_text`・`move_cursor`・`shrink_text`）だけ。更新後も古い DLL が各アプリに残るので、`SetContextRequest.predictions` を送った client の入力にだけ付ける。
- 辞書の予測はエンジンの `request_word_predictions`（`engine/rust/DECISIONS.md` の ADR-046）、入力の履歴は `crates/server/src/history.rs`。

## 候補に添える説明

- 校正支援が足した候補（「ら抜きの訂正」など）と、打ち間違いの補正で先頭に置いた候補（「打ち間違いの補正」。2 番目に置いたときは付けない）には、行の右に説明を `span.note` で添える。server が `Suggestion.note`（文節変換では `EditClausesResponse.notes`）で返し、client が `SetCandidateRequest.notes` で渡す。ui は判定せず、文字列を `textContent` で出すだけにする。
- 記憶を消した結果（`shared::forget_note`）も同じ `span.note` に出す。Delete キーも×も client が server に頼み、`notes` を書き換えて一覧を送り直す。×は幅を常に取り（出したときに窓の右端が切れないように）、指したときだけ出るので、説明が無いとキーで消えたことが分からない。
- 忘れた後に変換し直しても出ない候補は、server（`remove_forgotten`）と client の両方の一覧から外す。添字がずれないよう、一覧を外せる client だけが `ForgetCandidateRequest.remove` を付ける。先頭を外すときは、それを直した校正の候補も続けて外すので、外した件数（`removed`）で合わせる。
- 忘れた候補を同じ入力で確定しても、覚え直さない（`Engine.forgotten`）。文節に分けて確定しても、その候補の一部なら覚えない。更新前から開いているアプリの client は、忘れた候補を一覧から外せず、そのまま確定するため。
- ×は ui が `SetCandidateRequest.forget` の窓へ `PostMessage` で知らせる（番号は一覧の文字列から作り、古い一覧のものは client が捨てる）。知らせる先が無い（更新前から開いているアプリ）か送れないときだけ、ui が server に直接頼んで `finishForget` で書き、一覧からは外さない。client が 4 秒たっても一覧を送り直さなければ、消せなかったと書いて×を戻す。
- 語釈・学習済みの×と同じ行に並ぶので、`span.note` と `span.width` は隣り合うとき `margin-left` を詰める。
- `span.width`（`widthLabel`）は、英字・数字・記号を含む候補すべてに「(半角)」「(全角)」「(全角・半角)」を出す。「、。「」・」と全角空白は全角しか打たないので、それだけの候補のときに限る（文の候補すべてに「(全角)」が付かないように）。

## 語釈

ui が `Gloss\gloss.bin` を表記と読みで引きます。引き方・出典と拾う範囲・ライセンス表示・ファイル形式は [gloss-lookup.md](gloss-lookup.md) にあります。語義・類義語・語源のどれも無い候補を選んでいる間は、右の面（`#gloss`）を出しません。

## 選択の上のボタンのフォント

`crates/client/fonts/KuzuKeyButton-{Regular,Bold}.ttf` は、同梱の IBM Plex Sans JP（`target/fonts` の woff2）から、ボタンに出す字だけを抜き出したものです。ボタンの文言かキーの表記を変えたら、作り直します（字が足りなければ `the_bundled_fonts_have_every_letter` が失敗します）。

- fontTools（`uv run --with "fonttools[woff]"`）の `subset` で、使う字だけを残し、ヒント・縦書きの表・レイアウト機能を外して、TrueType の ttf で保存します。
- OFL の予約名「Plex」を使えないので、`name` の表のファミリー名・フル名・PostScript 名を「KuzuKey Button」に変えます。著作権とライセンスの項目（0・13・14）は残します。
