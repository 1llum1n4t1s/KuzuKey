# 変換の品質の測定

- 変換の順位や Zenzai の扱いを変えたら、`scripts/Measure-Quality.ps1 -Name 名前 -Base 比べる名前` で変更の前後を測る。1 件ずつの結果は `target/quality` に出る。辞書とモデルが要り、CI では動かない。
- 測る文を変える前と、`chat` の正解率を読むときは `crates/server/tests/data/README.md` を読む（スクリプトで作り直す表があり、`chat` は表記の違いも外れに数えるため）。
- 変換の順位や辞書を変えたときは、打ち間違いの補正の閾値が辞書の点数に依存するので、`typo_measure` でも測る（[settings-flow.md](settings-flow.md)）。
