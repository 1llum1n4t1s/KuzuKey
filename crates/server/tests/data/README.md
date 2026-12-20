# 品質測定の文

`scripts/Measure-Quality.ps1`（`tests/quality.rs`）が読む、読みと正解の表です（`読み<TAB>正解`、正解は `|` で複数）。

- `quality-daily.tsv`: 仕事や開発で打つ文（手書き）
- `quality-spoken.tsv`: 話し言葉の文（手書き）
- `quality-chat.tsv`: RealPersonaChat の雑談から作った 300 文。手で直さず、`tests/scripts/spoken-chat.ts` で作り直します

## quality-chat.tsv

[RealPersonaChat](https://github.com/nu-dialogue/real-persona-chat)（山下ほか、2023。CC BY-SA 4.0）の `real_persona_chat/dialogues` の発話を使っています。対話の ID から決めた順で、1 つの対話から 1 文を選び、丁寧語・固有名詞・数字・英字・記号を含むものと読みが付かないものは除いています。読みは kuromoji（IPADIC）が付け、句読点は読みにも正解にも入れません。正解は話者が書いた表記 1 つだけなので、「ほしい」と「欲しい」のような表記の違いでも外れになります。先頭の正解率より、候補 10 件の正解率と、変更の前後の差を見てください。

- 取得: `https://github.com/nu-dialogue/real-persona-chat/archive/refs/tags/v1.0.0.zip`（SHA-256 `9b831fe9d117f8ab5b1ce23c122393a039e468eeeaf4e7fd0404d8873ac87140`）
- 作り直し: 展開して `bun --no-env-file crates/server/tests/scripts/spoken-chat.ts <展開先>/real_persona_chat/dialogues crates/server/tests/data/quality-chat.tsv 300`
- 話者を特定したり、なりすましたりする用途には使いません（コーパスの注意書きに従う）
