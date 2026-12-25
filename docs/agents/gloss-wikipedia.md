# 語釈の Wikipedia データの作り直し

`crates/gloss/data/wikipedia.tsv.bz2`（変換辞書にある語の記事の導入の段落）は、ダンプが約 4.8 GB と大きいので全体ビルドでは作らない。作り直すのは、次のどれかを変えたときだけ。

- `crates/gloss/src/wikipedia.rs`（`wikitext.rs` のうち、そこから使う `POINTS_ELSEWHERE`・`plain`・`render` などを含む）
- ダンプ
- 変換辞書の Mozc のコミット

```powershell
cargo run --release -p gloss --features build --bin gloss-build -- wikipedia <ダンプ> target/dictionary-source/src/data/dictionary_oss crates/gloss/data/wikipedia.tsv.bz2
```

bzip2 の展開が主で、約 15 分かかる。ダンプの日付は `gloss-build.rs` の `WIKIPEDIA_DATE` と `NOTICE.md` に合わせる。

ダンプ（`jawiki-<日付>-pages-articles.xml.bz2`）は `https://dumps.wikimedia.org/jawiki/<日付>/` から取り、同じ場所の `dumpstatus.json` の `md5` と照合する。`target/gloss-dump` に置き、リポジトリには入れない。

現在のもの:

- 日付: `20261201`
- サイズ: 4,810,201,621 バイト
- MD5: `ec37677776ab63b2b2f398a55dda36fd`
- SHA-256: `DB4BDCF6F84D3C5664A51C941640B7FBB61C6FB99D92AA1F392107D485EDADEA`

作り直すと導入の長さの分布（文字数で切る前の百分位）が出るので、`wikipedia.rs` の `MAX_LEAD_CHARS` を見直す目安にする。現在は 900 で、2026-12 の測定では変換辞書にある語の記事の約 99% が収まる。
