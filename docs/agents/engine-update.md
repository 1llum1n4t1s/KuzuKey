# engine/ の更新

- `engine/` は AzooKeyKanaKanjiConverter（https://github.com/azooKey/AzooKeyKanaKanjiConverter）の subtree で、取り込み済みの最後のコミットは `6da8174`。
- 本家の更新を取り込むには `git subtree pull --prefix=engine https://github.com/azooKey/AzooKeyKanaKanjiConverter.git main`（`git merge -Xsubtree=engine/` と同じ）。取り込んだら `engine/rust/MAP.md` の対象コミットを更新し、Swift の変更に当たる Rust の単位とテストを見直す（`rust-anything map` が、移植後に元が変わった単位を出す）。
- `engine/rust/` は本家に無いので、取り込みでは衝突しない。辞書の submodule（`engine/Sources/.../azooKey_*_storage`）は、ルートの `.gitmodules` に載せてある。
