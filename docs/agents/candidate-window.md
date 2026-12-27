# 候補ウィンドウの見た目と語釈

## 見た目

- フォントは exe の隣の `fonts`（`cargo make fetch_fonts` が固定版・SHA-256 つきで取得）を独自スキーム `kuzukey://` で渡す。設定の `appearance` は候補を出すたびに読み直す。
- 2 つのページ（候補ウィンドウ・入力モード表示）に共通の書体・外枠・テーマ反映は `crates/ui/src/base.css`・`appearance.js`、配色（`--kz-*`）は `palette.css` に置く。`palette.css` は設定アプリの「外観」の見本も読むので、変えたら両方の表示を確かめる。

- WebView2 の描画・browser プロセスが落ちたら、ui は終了せずに WebView を作り直す（`crates/ui/src/recovery.rs`。作るのは 60 秒に 3 回までで、打ち切った後も次に表示するときに上限内なら作り直す）。入力モード表示のページも読み込み後に `ready` を送り、最後の文字と外観を受け取り直す。設定が一時的に読めないときは、今の外観を保つ。

## 位置

- WebView2 はモニターの拡大率に Windows の「テキストのサイズ」も掛けて描くので、ui は窓の大きさ・位置・幅の上限にも同じ倍率を掛ける（入力モード表示の窓は変えない）。
- ui は物理 px で窓を置く。拡大率に対応していないアプリは拡大前の座標を返すので、client が `text_rect`（`crates/client/src/tsf/edit_session.rs`）で物理 px に直してから `SetWindowPosition` で渡す。`GetTextExt` の値をそのまま送ると、候補ウィンドウが左上にずれて文字に重なる。

- 言い換えの一覧（`SetPositionRequest.above`）は、選択した文章の上に出し、入らなければ下に出す。箱が出て伸びても側が入れ替わらないよう、最初に「今の高さと 案の箱の高さの上限（`ABOVE_RESERVED_HEIGHT`）の大きいほう」で側を決め（`utils.rs` の `opens_above`）、窓を隠すまで保つ。入力モード表示の位置は変えない。

## 行のクリック

- 行をクリックで選べるのは、`SetCandidateRequest.choice` がある一覧（言い換え）だけ。そのときだけ手のカーソルとホバーを出し、通常の変換の見た目と操作は変えない。
- 行は描き直すたびに作り直すので、`click` イベントでなく、押した行と離した行の添字を比べる。押し始めを無視する時間、番号の振り方、client への知らせ方は [docs/design/rewrite.md](../design/rewrite.md) の「一覧と箱」。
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
- 語釈・学習済みの×と同じ行に並ぶので、`span.note` と `span.width` は隣り合うとき `margin-left` を詰める。

## 語釈

- ui が exe の隣の `Gloss\gloss.bin` を候補の表記と読みで引く（`crates/ui/src/glossary.rs`）。ui に常駐させるのは索引とキーだけで、値は引くたびにファイルから読む（全体を持つと `gloss.bin` と同じ大きさになる）。開くときも、索引とキーまでしか読まない（形式の説明は下）。ファイルが無い・壊れているときは語釈だけを出さず、候補の表示は続ける。
- 読みは、server の `Suggestion.reading`（文節変換では `Clause.reading`）から client が `SetCandidateRequest.readings` で渡す。同じ表記の別の語の語釈を取り違えないため。
- 活用した形・助詞つきの形は、表記のままで見つからないときに見出しの形へ戻して引く（`crates/gloss/src/deinflect.rs`）。
- 出典は Wiktionary・日本語 WordNet・Wikipedia の順で、前のものに無い語だけを後のもので補う。3 つのどれにも無い語や読みの一部は、最後に AI が書いた `crates/gloss/data/supplement.tsv`（`表記<TAB>読み<TAB>品詞<TAB>語釈`）で補う。確信の無い語は書かずに空ける。かなの項目の語義は、見出しごとの漢字表記（`【書く・描く】`）を見て、合う漢字の項目へ移す（`crates/gloss/src/wikitext.rs`）。
- 拾う範囲（上限は各ソースの定数）: Wiktionary は語義（1 項目 20・1 つの読み 8・1 語義 300 文字）と、その下の `##` の下位の語義（3 件）、`#*`・`#:` の用例（2 件・100 文字以内。末尾の `〔…〕`・`（人名「作品名」）`・`（…『書名』）` などの出典は外し、`1906年、人名「作品名」` のような出典だけの行は用例にせず（本文は次の `#*:` の行から採る）、URL・ISBN・青空文庫・底本が残るものと日本語でないものは捨てる）、`類義語` の節と `{{related}}` の `{{synonym}}:` の行、`語源` の節（日本語で書かれた行だけ）。日本語 WordNet は語釈と、その概念の用例 1 件（用例は概念ごとの訳例で、語を使っているとは限らないので、見出しの表記か語幹＝末尾のかなを除いたものを含むものだけ。無ければ用例なし）。Wikipedia は導入の段落（最初の見出しより前）を、完結した文の単位で 900 文字まで（実測では、変換辞書にある語の記事の 99% が収まる）。カテゴリ・ファイルへのリンクと URL は落とし、2 文目以降で「下記」「上記」「後述」「以下の」などの、載せていない部分を指す文に当たったらそこで止め、最初の文がそうなら語釈にしない。Wiktionary の語義でも、2 文目以降でこれらと「以下、」を含む文に当たったら、そこから後ろを落とす（「以下、語源・関連語・訳語は本義のもの。」など。最初の文は残す）。
- 補足の行は、同じ読みの語義があるときだけ出す。`resolve_kanji_forms` が案内の行（「…」の漢字表記）を消すときは、それに付いた用例・下位の語義も消し、語義に付かない補足の行は作らない（`drop_orphan_extras`）。`senses_for` も、語義の行が無く補足の行だけの読みは「合う語義なし」とし、ui は語義・類義語・語源がどれも無ければ「語釈なし」を出す。
- 値の形は、語義の行のほかに、品詞の欄が `~` で始まる補足の行（`~例` 用例、`~下` 下位の語義、`~類` 類義語、`~源` 語源）を持つ。`~例`・`~下` は直前の語義の続き、`~類`・`~源` は語全体の説明。読みの扱いは語義の行と同じ。補足の行が無い古い `gloss.bin` も、知らない `~` の行も、ui は壊れずに読む（知らない行は出さない）。語釈欄は、語義・用例（左に線）・下位の語義・類義語と語源（下の区切り線の後）を見分けて出す。
- 形式 `KZGLOSS2` はキーを値と分けて先に並べ、`Gloss::open` は索引とキーまでだけを読む（古い `KZGLOSS1` はキーと値が交互なので全体を読む）。そのため、値を長くしても、常駐メモリも最初の候補の遅れも一時のメモリも増えない（読むのは索引とキーの約 13MB）。拾う範囲を広げるときも、`gloss.bin` の大きさ（インストーラーの大きさに響く）を確かめる。
- データは CC BY-SA 4.0（日本語 WordNet の部分は NICT のライセンス）なので、`NOTICE.md` の表示と、同梱する `Gloss\LICENSE.txt`（`gloss-build.rs` の `license`）を残す。拾う範囲や上限を変えたら、この 2 つの「変更」の記述も合わせる。
- ファイルの形式は `crates/gloss/src/lib.rs` の冒頭が正本。形式を変えるときは `gloss-build`（feature `build`）と読み込みを同時に合わせる。
- データの取得・変換（`cargo make fetch_gloss`）とダンプの更新は [build-and-release.md](build-and-release.md) を読む。

## 選択の上のボタンのフォント

`crates/client/fonts/KuzuKeyButton-{Regular,Bold}.ttf` は、同梱の IBM Plex Sans JP（`target/fonts` の woff2）から、ボタンに出す字だけを抜き出したものです。ボタンの文言かキーの表記を変えたら、作り直します（字が足りなければ `the_bundled_fonts_have_every_letter` が失敗します）。

- fontTools（`uv run --with "fonttools[woff]"`）の `subset` で、使う字だけを残し、ヒント・縦書きの表・レイアウト機能を外して、TrueType の ttf で保存します。
- OFL の予約名「Plex」を使えないので、`name` の表のファミリー名・フル名・PostScript 名を「KuzuKey Button」に変えます。著作権とライセンスの項目（0・13・14）は残します。
