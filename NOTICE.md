# NOTICE

KuzuKey は、次のプロジェクトのソースコードを出発点にしています。GitHub 上のフォークではなく、独立したリポジトリとして作り直す計画です。

- [fkunn1326/azooKey-Windows](https://github.com/fkunn1326/azooKey-Windows)（MIT License, Copyright (c) 2026 fkunn1326）
  - 取り込んだコミット: `65835aa1afd9ae7fafd7c58a86ea017877ebc58f`

利用しているおもなプロジェクト:

- [azooKey/AzooKeyKanaKanjiConverter](https://github.com/azooKey/AzooKeyKanaKanjiConverter)（MIT License）: 変換エンジン
- [ensan-hcl/azooKey_dictionary_storage](https://github.com/ensan-hcl/azooKey_dictionary_storage)（Apache License 2.0）、[ensan-hcl/azooKey_emoji_dictionary_storage](https://github.com/ensan-hcl/azooKey_emoji_dictionary_storage): 辞書データ（サブモジュール）。変換辞書 `Dictionary` は、次の Mozc の辞書と混ぜて作り直したものです
- [google/mozc](https://github.com/google/mozc)（BSD 3-Clause License, Copyright 2010-2018, Google Inc.。コミット `83e3c2bc7dd937cdfaeefc12dffce68a1e4a58bb`）: 変換辞書 `Dictionary` の単語・つながりの点数。IPAdic（奈良先端科学技術大学院大学・ICOT）と沖縄辞書（Public Domain）を含みます。KuzuKey の形式に変換し、点数を azooKey の辞書と混ぜています（`crates/dictionary`）。条文は `Dictionary\LICENSE.txt`（導入先では `Dictionary-<版>\LICENSE.txt`）にあります
- [JMdict](https://www.edrdg.org/wiki/index.php/JMdict-EDICT_Dictionary_Project)（[CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/)）、[FrequencyWords](https://github.com/hermitdave/FrequencyWords)（CC BY-SA 4.0。OpenSubtitles の字幕から数えた英単語の頻度）、[SCOWL](http://wordlist.aspell.net/) 2020.12.07（Copyright 2000-2018 by Kevin Atkinson。含まれる UK Advanced Cryptics Dictionary は Copyright (c) J Ross Beresford 1993-1999. All Rights Reserved. 条文は `crates/dictionary/data/scowl-LICENSE.txt` と `Dictionary\LICENSE.txt` にあります）、[e2k](https://github.com/Patchethium/e2k)（Unlicense。モデルは Wiktionary と JMdict から学習）: 変換辞書 `Dictionary` の、片仮名の読みで引く英単語（`crates/dictionary/data/english.tsv`）。JMdict の外来語を抜き出し、無い語は英単語を e2k で片仮名にして足しています。このデータは CC BY-SA 4.0 で利用できます。This product uses the JMdict/EDICT dictionary files. These files are the property of the Electronic Dictionary Research and Development Group, and are used in conformance with the Group's licence (https://www.edrdg.org/edrdg/licence.html).
- [Wikidata](https://www.wikidata.org/)（CC0 1.0）: 変換辞書 `Dictionary` の、片仮名の日本語名で引くゲームタイトル（`crates/dictionary/data/game-titles.tsv`）
- [JMnedict](https://www.edrdg.org/enamdict/enamdict_doc.html)（[CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/)）: 変換辞書 `Dictionary` の苗字と下の名前（`crates/dictionary/data/names.tsv`。一部を抜き出して並びを付けたもので、このデータは CC BY-SA 4.0 で利用できます）。This product uses the JMnedict dictionary file. This file is the property of the Electronic Dictionary Research and Development Group, and is used in conformance with the Group's licence (https://www.edrdg.org/edrdg/licence.html).
- [日本語版 Wikipedia](https://ja.wikipedia.org/)（CC BY-SA 3.0・GFDL。各記事の執筆者は、記事の履歴にあります）: 単語どうしの相性の表 `Dictionary\affinity.bin` と、変換辞書 `Dictionary` の単語の点数に足した値。[wikimedia/wikipedia](https://huggingface.co/datasets/wikimedia/wikipedia) の `20231101.ja` と、次の FineWeb-2 の文章から、単語の使われる回数と組が続く度合いを数えたものです（文章そのものは含みません）。この値は [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/) で利用できます。プログラムのライセンスには影響しません
- [FineWeb-2](https://huggingface.co/datasets/HuggingFaceFW/fineweb-2) の `jpn_Jpan`（[ODC-By 1.0](https://opendatacommons.org/licenses/by/1-0/)）: 上と同じ値。Contains information from FineWeb-2, which is made available under the ODC Attribution License
- [ku-nlp/gpt2-small-japanese-char](https://huggingface.co/ku-nlp/gpt2-small-japanese-char) のトークナイザーデータ（CC BY-SA 4.0）: `engine/rust/crates/efficient-ngram` が実行ファイルに埋め込んでいます
- [sizumita/mitsume-engine](https://github.com/sizumita/mitsume-engine)（Apache License 2.0。コミット `9177a4df5e5503566304d26b442b95dccdca3b86`）: ニューラル変換の推論。`third_party/mitsume-engine` に写し、変えたところは `KUZUKEY.md` に書いています。実行ファイルに含まれる単漢字・記号・絵文字の表（Mozc・Unicode）の条文は、インストール先の `licenses` フォルダーにあります
- [sizumita/mitsume-v1-nano](https://huggingface.co/sizumita/mitsume-v1-nano)（リビジョン `439969321d08f1a198bb0ce77cb933d98b35bd3f`）、[sizumita/mitsume-v1-medium](https://huggingface.co/sizumita/mitsume-v1-medium)（リビジョン `45bda2ec1a10bc71b407940744a03b692f7b5fe8`）（Apache License 2.0）: ニューラル変換のモデルと辞書。**インストーラーには同梱せず**、KuzuKey も再配布しません。有効にした利用者の PC が Hugging Face から取得し、変更せずに使います。辞書は Mozc（BSD 3-Clause License）と [SudachiDict](https://github.com/WorksApplications/SudachiDict)（Apache License 2.0。UniDic と NEologd の一部を含みます）から作られたものです
- [tencent/Hy-MT3-1.8B-GGUF](https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF)（[Apache License 2.0](https://huggingface.co/tencent/Hy-MT3-1.8B/blob/3e6f986e50bc409f31168973183bf653b236174d/LICENSE.txt), Copyright (C) 2026 Tencent）: 文章の言い換え・翻訳のモデル `Hy-MT3-1.8B-Q4_K_M.gguf`（リビジョン `02969629feae5b30a9c084179517a5de188f8862`）。**インストーラーには同梱せず**、KuzuKey も再配布しません。言い換えをオンにした利用者の PC が Hugging Face から取得し、変更せずに使います
- [ggml-org/llama.cpp](https://github.com/ggml-org/llama.cpp)（MIT License, Copyright (c) 2023-2026 The ggml authors。`ggml-cpu/llamafile/sgemm.cpp` は Copyright 2024 Mozilla Foundation、同じ MIT License）: ニューラル変換と文章の言い換えの推論。zenz-v3.5 を読むために、[azooKey/llama.cpp の PR 1](https://github.com/azooKey/llama.cpp/pull/1)（コミット `1d50055`、MIT）の変更を移植して改造しています（`third_party/llama-cpp-sys-2`）。[utilityai/llama-cpp-rs](https://github.com/utilityai/llama-cpp-rs)（`llama-cpp-2`、MIT OR Apache-2.0）経由で静的にリンクしています（CPU のみ）
- [Wiktionary 日本語版](https://ja.wiktionary.org/)（[CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/)。各項目の執筆者は、項目の履歴にあります）: 候補ウィンドウに出す語釈 `Gloss\gloss.bin`。ダンプ `20261201` から、日本語の項目の語釈（語義・下位の語義）・用例・類義語・語源だけを取り出し、リンクとテンプレートを文字に直して切り詰めたもの（1 項目 20 語義まで（1 つの読みにつき 8 まで）、1 語義 300 文字まで、用例は 1 語義 2 件・100 文字までで出典の書誌情報は除く、下位の語義は 1 語義 3 件まで、類義語は 160 文字まで、語源は 300 文字まで。載せていない節を指す 2 文目以降の文（「以下、」など）から後ろは除き、読みの項目から漢字表記の項目へ語義を移す。`crates/gloss`）です。このデータファイルは同じ CC BY-SA 4.0 で利用できます。プログラムのライセンスには影響しません。Wiktionary に無い語は、次の 2 つと、AI が書いた語釈で補っています。同じ内容は `Gloss\LICENSE.txt`（導入先では `Gloss-<版>\LICENSE.txt`）にもあります
  - [日本語 WordNet](https://bond-lab.github.io/wnja/) 2.1（NICT のライセンス。条文は `crates/gloss/data/wnja-LICENSE.txt`）: 語ごとに、概念の日本語の語釈（1 つの読みにつき 5 まで）と、その概念の用例のうち語の表記を含むもの（1 語義に 1 件）を取り出したもの
  - [Wikipedia 日本語版](https://ja.wikipedia.org/)（CC BY-SA 4.0。各記事の執筆者は、記事の履歴にあります）: ダンプ `20261201` から、変換辞書にある語の記事の導入の段落（最初の見出しより前の本文）を、完結した文の単位で 900 文字までに切り詰めて取り出したもの（`crates/gloss/data/wikipedia.tsv.bz2`）
  - 上の 3 つに語釈が無い、よく使う語の一部は、Anthropic の AI「Claude」が書きました（`crates/gloss/data/supplement.tsv`）。人による全件の確認はしていないので、誤りを含むことがあります
- [IBM Plex Sans JP](https://github.com/IBM/plex)（[SIL Open Font License 1.1](https://openfontlicense.org/open-font-license-official-text/), Copyright © 2017 IBM Corp. with Reserved Font Name "Plex"）: 候補ウィンドウなどの既定のフォント。`@ibm/plex-sans-jp` 3.0.0 の Regular・Bold の woff2 を変更せずに `fonts` フォルダーへ同梱しています。ライセンス全文は `fonts\OFL.txt` にあります。選択した文章の上のボタンには、同じ 2 つから使う字だけを抜き出して「KuzuKey Button」と改名したもの（`crates/client/fonts`。同じ OFL 1.1）を DLL に入れて使います
- [Lucide](https://lucide.dev)（ISC License, Copyright (c) 2026 Lucide Icons and Contributors。Feather 由来のアイコンは MIT License, Copyright (c) 2013-present Cole Bemis）: 設定アプリのアイコン（npm の `lucide-react`）。条文は、設定アプリの「バージョン」の「ライセンスを表示」にあります

CC BY-SA 4.0 の条文は https://creativecommons.org/licenses/by-sa/4.0/legalcode.ja にあります。その他の条文は、それぞれのリポジトリを参照してください。

## llama.cpp（ggml）の MIT License

MIT License

Copyright (c) 2023-2026 The ggml authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

`ggml-cpu/llamafile/sgemm.cpp`（Copyright 2024 Mozilla Foundation）と `llama-cpp-2`（utilityai）も、上と同じ MIT License の条件で使っています（著作権者の表示はそれぞれのソースに従います）。

