# 辞書を作るためのデータ

## affinity.bin・words.bin

文章から数えた点数の表です（仕組みは `engine/rust/DECISIONS.md` の ADR-036・ADR-037・ADR-039）。文章そのものは入っておらず、語のハッシュと得点だけです。

- `affinity.bin`: 内容語の組 2,245,810 と、隣り合う内容語と助詞などの組 2,041,234 と、離れた内容語と名詞の組 10,037,029 の得点。辞書に入れて配ります。SHA-256 は `cf74c595d9a59c033b00c716d9a109a2e13e7df6d5ac5b5c2fe7727af838ed6c`
- `words.bin`: 単語 522,623 の点数に足す値。辞書を作るときだけ使います。SHA-256 は `e3283e68c933204603df0f583b9d71bf4c40a07eabada8b200a1116ec9cd0053`
- どちらもライセンスは CC BY-SA 4.0

元の文章は次の 2 つです。

- 日本語版 Wikipedia: [wikimedia/wikipedia](https://huggingface.co/datasets/wikimedia/wikipedia)（リビジョン `b04c8d1ceb2f5cd4588862100d08de323dccfbaa`、`20231101.ja`。データセットの表示は CC BY-SA 3.0 と GFDL）
- 使ったファイル（`train-0000N-of-00015.parquet`）と SHA-256:
  - 00002 `683f2ce3f5fa6c9b763c91c1d89ce9971a08eafa4f8f9bd8866e2a747e0c3fc8`
  - 00003 `384387ad7efd966b410f45d8a3317977e53817f701e7e6fbf56eb8c15f481410`
  - 00004 `16bfb8cfc7b53084fb0e76ebaf9e3ab8e82d775a045e7781f96494a2277e2dae`
  - 00005 `98fd014a7863168c5d23b8df3de874654bf1d858e5e67ffd003864ade5ae5723`
  - 00006 `ea69e7a0ec68d5d3279a30820fb5bd496759daa32ec4f03146ff62a414ca5420`
  - 全部で 12,188,572 文
- Web の文章: [HuggingFaceFW/fineweb-2](https://huggingface.co/datasets/HuggingFaceFW/fineweb-2)（リビジョン `af9c13333eb981300149d5ca60a8e9d659b276b9`、`data/jpn_Jpan/train`。ODC-By 1.0）
- 使ったファイル（`000_0000N.parquet`）と SHA-256。どれも先頭の 350 行グループだけ
  - 0 `7b049453830d0e91806744d1860d094be533ad43864cd1e6e076c21b95e25e74`
  - 1 `f78775f856444e9c901955499a585a797dcbea624f11e1187483f7be1daffbc3`
  - 2 `b4f82dab57443db60ed100852c1875eb0c5e4e1e147749236a4751ed5c081315`
  - 3 `27bca2f6d03ebfb9478a44d6dbdee93a7b1657c5e81a365dccf2fa0f119c1b9a`
  - 4 `5855cffce01383c83b6804e5e723aaa53e2869bb6b4fe6aa7620bba7716d0156`
  - 全部で 46,044,660 文

鍵（`affinity.rs` の `key`・`role`）か品詞の対応を変えたときは、表も作り直します。元の文章を区切るのには、表を足す前の辞書（`dictionary-build` の最後の引数を省いたもの）を使います。文章のファイルは合わせて約 6 GB です。組を数える間は、メモリーを 10 GB ほど使います。すぐ前の文の語も数えるので、文章の並びは変えません。表の形式（`affinity.rs` の `MAGIC`）を変えたときは、最初の `Build-Dictionary.ps1` が古い表を読めずに失敗しますが、Mozc の辞書の取得は済んでいるので、そのまま次へ進めます。

```powershell
./scripts/Build-Dictionary.ps1
bun --no-env-file crates/dictionary/scripts/extract-text.ts <parquet の URL> <文章のファイル> [350]   # ファイルごとに。350 は FineWeb-2 だけ
$azookey = 'engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary'
cargo run --release -p dictionary --features build --bin dictionary-build -- target/dictionary-source/src/data $azookey <表を足す前の辞書>
cargo run --release -p dictionary --features build --bin affinity-build -- <表を足す前の辞書> crates/dictionary/data <文章のファイル>...
./scripts/Build-Dictionary.ps1
```

## extra-words.tsv

Mozc と azooKey の辞書に無い語です（`よみ<TAB>表記`、`#` で始まる行は注）。新しい作品名など、元の辞書にまだ入っていない固有名詞を足します。品詞と点数はどの語も同じで、語ごとに決めません。元の辞書に同じ読みと表記が入ったら、そちらが使われます。

## cid-to-mozc.txt

今の品詞 ID（行番号 - 1）ごとの、接続の点数を借りる Mozc の品詞 ID です。`mozc_cids.rs` と一緒に `scripts/part-of-speech.ts` で作ります。
