# 変換辞書と文書からの言葉の拾い出し

## `crates/dictionary`

配布する変換辞書（`Dictionary`）を Mozc・azooKey の辞書と `data` の表から作ります。`scripts/Build-Dictionary.ps1` が `target/dictionary` に出力し、同梱の `Dictionary\LICENSE.txt` も作ります。

`data` にはスクリプトで作り直すので手で直さない表があるため、語を足す前と、品詞の対応・点数・表を変える前に [crates/dictionary/data/README.md](../../crates/dictionary/data/README.md) を読んでください。

## `crates/document-words`

設定アプリの「文書から追加」が使う、文書からの言葉の拾い出しと読み付けです。特定の語を名指しした表は持ちません。テストは `scripts/Build-Dictionary.ps1` が作る辞書を使います。
