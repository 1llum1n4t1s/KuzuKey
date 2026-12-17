# 同点で揺れるケース（ADR-010）

元の anco を、作業フォルダーと環境変数の長さを変えて13回ずつ動かし（1回は `SWIFT_DETERMINISTIC_HASHING=1`）、出力が揺れたのが次の15件。

この15件は `rust-anything.cases.json` の追跡（digest）から外れている。記録を手で直したため、replay は `[..]` をワイルドカードとして読む。これは確認を緩めた扱いで、本人が ADR-010 で受け入れた。

## 順序だけ揺れる（6件）

同点の候補が上位に全部入り、並びだけ変わる。記録は観測した実際の行のままで、`rust-anything.json` の `unordered` で順不同に比べる。

| ケース | 引数 |
| --- | --- |
| run-top5-6 | `run こんにちは -n 5` |
| run-roman-4 | `run konnnichiha -n 5 --roman2kana` |
| run-roman-eng-4 | `run konnnichiha -n 5 --roman2kana --mix_english_candidate` |
| trap-006-run | `run héllo wörld -n 5` |
| trap-212-run | `run héllo wörld -n 5 --config_n_best 1` |
| trap-213-run | `run héllo wörld -n 10 --config_n_best 30` |

## 上位で切られて、どれが入るかも揺れる（9件）

揺れた行だけを、共通の頭＋`[..]` にした。スコアを出すケースは、スコアの値を残してある。

| ケース | 引数 | 揺れた行 | 記録の形 |
| --- | --- | --- | --- |
| run-top1-6 | `run こんにちは` | 1 | `こんにちは[..]` |
| run-typo-off-6 | `run こんにちは -n 3 --config_typo_mode off` | 1, 2 | `こんにちは[..]` |
| run-typo-on-6 | `run こんにちは -n 3 --config_typo_mode on` | 1, 2 | `こんにちは[..]` |
| run-score-6 | `run こんにちは -n 3 --report_score` | 1, 2 | `[..] score: -4.7947006` |
| trap-005-run | `run héllo wörld` | 1 | `héllo wörld[..]` |
| trap-214-h-llo-w-rld | `héllo wörld` | 1 | `héllo wörld[..]` |
| trap-072-run | `run héllo wörld -n 3 --config_typo_mode off` | 1, 2 | `héllo wörld[..]` |
| trap-073-run | `run héllo wörld -n 3 --config_typo_mode on` | 1, 2 | `héllo wörld[..]` |
| trap-069-run | `run héllo wörld -n 3 --report_score` | 1, 2 | `héllo wörld[..] score: -140.89029` |

`run-typo-off-6`・`trap-069-run`・`trap-073-run` は、記録時の `...`（何行でも合う）を外し、行数を固定した。

## ConverterAPI の golden（`crates/kana-kanji-converter/tests/converter_api_golden.rs`）で揺れた 11 件

`tools/swift-golden/converter` の `ApiGolden api` で、各ケースだけを入れた入力を、環境変数の長さ（37 文字ずつ 6 段階）を変えて 6 回動かした。同じ入力でも、Swift 自身が `main`・`prediction` を変える。`first`・`english` は 6 回とも同じ。観測した結果の数は、6 回と記録済みの golden を合わせた異なる並びの数。

| ケース | 入力 | 揺れ（main の異なる結果 / prediction の異なる結果） | 揺れ方 |
| --- | --- | --- | --- |
| app-run-top5-6 | こんにちは（direct・N_best 5） | 4 / 4 | 同点（値 -4.7947006）の候補の並びと、N_best の切れ目で入るもの（あ・ぁ・ー）。集まりは同じ |
| app-run-typo-off-6 | こんにちは（typo off） | 5 / 5 | 同上 |
| app-run-typo-on-6 | こんにちは（typo on） | 4 / 4 | 同上 |
| app-run-roman-4 | konnnichiha（roman） | 4 / 4 | 同上 |
| app-run-roman-eng-4 | konnnichiha（roman・英語候補） | 3 / 3 | 同上 |
| x-rm-konnnichiha | konnnichiha（roman） | 4 / 4 | 同上 |
| app-run-top1-47 | ひこうき | 2 / 1 | 同じ text「✈」の候補（ruby ヒコウ・ヒコウキ）を 1 つにまとめるとき、どちらが残るかが変わる |
| app-run-top5-47 | ひこうき | 2 / 1 | 同上 |
| g-c0141 | ひろしまのおこのみやき（typo on） | 2 / 1 | 同じ text「陽」の候補（値 -30 の ruby ヒロと別の候補）のどちらが残るかが変わる |
| g-c0158 | とっとりけんとっとり | 2 / 1 | 同じ text「取」で同上 |
| g-c0546 | さくらがさいているこうえん（roman・typo automatic） | 2 / 1 | 同じ text「桜」「櫻」（値 -30 の ruby サクラガと ruby サクラ）で同上 |

Rust は、6 回の観測のどれかと、件数・値の並び・候補の集まりが一致する（`api_variants.json`）。照合では並びと、まとめるときに残るほうを比べない（ワイルドカード）。他の 994 件は Swift の記録と完全に一致する。
