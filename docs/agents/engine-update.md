# engine/ の更新

- `engine/` は AzooKeyKanaKanjiConverter（https://github.com/azooKey/AzooKeyKanaKanjiConverter）の subtree で、取り込み済みの最後のコミットは `6da8174`。
- 本家の更新を取り込むには `git subtree pull --prefix=engine https://github.com/azooKey/AzooKeyKanaKanjiConverter.git main`（`git merge -Xsubtree=engine/` と同じ）。取り込んだら `engine/rust/MAP.md` の対象コミットを更新し、Swift の変更に当たる Rust の単位とテストを見直す（`rust-anything map` が、移植後に元が変わった単位を出す）。
- Rust 側には、誤変換を直すために本家とわざと変えた挙動（`engine/rust/DECISIONS.md` の「本家と違う挙動」の ADR。ADR-032・ADR-034〜ADR-040）がある。ADR-035〜ADR-039 は、辞書のフォルダーに `scoring.json` があるときだけ働く（本家の辞書では本家と同じ点数になり、golden テストはこの状態で比べる）。本家の同じ処理が変わったときは、黙って上書きせず、違いを残すかを決めて ADR に書く。ユーザー辞書の LOUDS の書き出しと読み込み（ADR-033）は server が使うので残す。
- `engine/rust/` は本家に無いので、取り込みでは衝突しない。辞書の submodule（`engine/Sources/.../azooKey_*_storage`）は、ルートの `.gitmodules` に載せてある。配布する辞書は、これと Mozc の辞書から `scripts/Build-Dictionary.ps1` が作る。品詞 ID か `charID.chid` が変わる更新では、`crates/dictionary/scripts/part-of-speech.ts` の対応と学習データの互換も見直す。
