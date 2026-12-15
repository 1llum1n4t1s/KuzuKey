# 候補ウィンドウの見た目と語釈

## 見た目

- フォントは exe の隣の `fonts`（`cargo make fetch_fonts` が固定版・SHA-256 つきで取得）を独自スキーム `kuzukey://` で渡す。設定の `appearance` は候補を出すたびに読み直す。
- 2 つのページ（候補ウィンドウ・入力モード表示）に共通の書体・外枠・テーマ反映は `crates/ui/src/base.css`・`appearance.js`、配色（`--kz-*`）は `palette.css` に置く。`palette.css` は設定アプリの「外観」の見本も読むので、変えたら両方の表示を確かめる。

## 語釈

- ui が exe の隣の `Gloss\gloss.bin` を候補の表記と読みで引く（`crates/ui/src/glossary.rs`）。ファイルが無い・壊れているときは語釈だけを出さず、候補の表示は続ける。
- 読みは、server の `Suggestion.reading`（文節変換では `Clause.reading`）から client が `SetCandidateRequest.readings` で渡す。同じ表記の別の語の語釈を取り違えないため。
- 活用した形・助詞つきの形は、表記のままで見つからないときに見出しの形へ戻して引く（`crates/gloss/src/deinflect.rs`）。
- ファイルの形式は `crates/gloss/src/lib.rs` の冒頭が正本。形式を変えるときは `gloss-build`（feature `build`）と読み込みを同時に合わせる。
- データの取得・変換（`cargo make fetch_gloss`）とダンプの更新は [build-and-release.md](build-and-release.md) を読む。
