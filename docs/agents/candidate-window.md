# 候補ウィンドウの見た目と語釈

## 見た目

- フォントは exe の隣の `fonts`（`cargo make fetch_fonts` が固定版・SHA-256 つきで取得）を独自スキーム `kuzukey://` で渡す。設定の `appearance` は候補を出すたびに読み直す。
- 2 つのページ（候補ウィンドウ・入力モード表示）に共通の書体・外枠・テーマ反映は `crates/ui/src/base.css`・`appearance.js`、配色（`--kz-*`）は `palette.css` に置く。`palette.css` は設定アプリの「外観」の見本も読むので、変えたら両方の表示を確かめる。

## 位置

- ui は物理 px で窓を置く。拡大率に対応していないアプリは拡大前の座標を返すので、client が `text_rect`（`crates/client/src/tsf/edit_session.rs`）で物理 px に直してから `SetWindowPosition` で渡す。`GetTextExt` の値をそのまま送ると、候補ウィンドウが左上にずれて文字に重なる。

## 校正支援の説明

- 校正支援が足した候補には、行の右に説明（「ら抜きの訂正」）を `span.note` で添える。server が `Suggestion.note`（文節変換では `EditClausesResponse.notes`）で返し、client が `SetCandidateRequest.notes` で渡す。ui は判定せず、文字列を `textContent` で出すだけにする。
- 語釈・学習済みの×と同じ行に並ぶので、`span.note` と `span.width` は隣り合うとき `margin-left` を詰める。

## 語釈

- ui が exe の隣の `Gloss\gloss.bin` を候補の表記と読みで引く（`crates/ui/src/glossary.rs`）。ファイルが無い・壊れているときは語釈だけを出さず、候補の表示は続ける。
- 読みは、server の `Suggestion.reading`（文節変換では `Clause.reading`）から client が `SetCandidateRequest.readings` で渡す。同じ表記の別の語の語釈を取り違えないため。
- 活用した形・助詞つきの形は、表記のままで見つからないときに見出しの形へ戻して引く（`crates/gloss/src/deinflect.rs`）。
- 出典は Wiktionary・日本語 WordNet・Wikipedia の順で、前のものに無い語だけを後のもので補う。3 つのどれにも無い語や読みの一部は、最後に AI が書いた `crates/gloss/data/supplement.tsv`（`表記<TAB>読み<TAB>品詞<TAB>語釈`）で補う。確信の無い語は書かずに空ける。かなの項目の語義は、見出しごとの漢字表記（`【書く・描く】`）を見て、合う漢字の項目へ移す（`crates/gloss/src/wikitext.rs`）。
- ファイルの形式は `crates/gloss/src/lib.rs` の冒頭が正本。形式を変えるときは `gloss-build`（feature `build`）と読み込みを同時に合わせる。
- データの取得・変換（`cargo make fetch_gloss`）とダンプの更新は [build-and-release.md](build-and-release.md) を読む。
