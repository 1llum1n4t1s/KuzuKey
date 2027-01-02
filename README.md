<div align="center">

<img src="frontend/src-tauri/icons/128x128@2x.png" alt="KuzuKey のロゴ" width="128">

# KuzuKey

### 打つそばから、漢字になる。

KuzuKey は、入力しながら変換結果が見える「ライブ変換」を備えた、Windows 向けの日本語入力（IME）です。<br>
変換はすべて PC の中で行い、打った文字を外へ送りません。

</div>

**KuzuKey** は、[AzooKeyKanaKanjiConverter](https://github.com/azooKey/AzooKeyKanaKanjiConverter) を Rust に移植した変換エンジンに、ニューラルかな漢字変換 [Mitsume](https://github.com/sizumita/mitsume-engine) を組み合わせた、Windows 向けの日本語 IME です。

> 🍡 名前は葛餅（くずもち）＋ Key から。

このプロジェクトは、azooKey 本家・Microsoft・azooKey-Windows のいずれの公式プロジェクトでもなく、独立して開発しています。

## 機能

- ライブ変換
- ニューラルかな漢字変換（追加の導入は不要。CPU だけで動きます。既定は無効で、有効にするとモデル約 630 MB をダウンロードします）
- 選んでいる候補の語釈（意味）の表示
- 学習機能
- ユーザー辞書（自分の Google ドライブか、選んだフォルダー経由で、ほかの端末と同期できます。語はそのまま保存されるので、自分だけが使うアカウントやフォルダーを選んでください）
- 配色・フォントの変更、背景が透けるリキッドグラス（Windows 11）
- キー設定（Microsoft IME / ATOK / macOS / Mozc）
- 辞書のインポート・エクスポート
- 文書からの単語の追加（テキスト・CSV・Markdown・PDF・Word・PowerPoint・Excel）
- 予測候補（前に確定した文と辞書の言葉を、入力中の候補の一覧の先頭に表示）
- 確定した文字の再変換（範囲選択して「変換」キー）
- 選択した文章の言い換えと、翻訳（日本語から英語・中国語・韓国語へ、外国語から日本語へ）（言い換えは、誤字を直して整える・丁寧・くだけた・短く。範囲選択して、上に出る「言い換え・翻訳」ボタンか Ctrl+変換で始め、一覧から選びます。CPU だけで PC の中で処理します。既定は無効で、有効にするとモデル約 1.35 GB をダウンロードします）
- 校正支援（ら抜き言葉・れ足す言葉・さ入れ言葉・二重敬語・助詞の重なりを直した候補を表示）

各機能の使い方は [docs/settings.md](docs/settings.md)、変更点は [CHANGELOG.md](CHANGELOG.md) を参照してください。

## インストール

インストーラー [kuzukey-setup-1.1.8.exe](https://kuzukey.kagayoi.com/1.1.8/kuzukey-setup-1.1.8.exe) をダウンロードして実行します。インストールした利用者の入力方式の一覧（日本語）に KuzuKey が追加され、アンインストール時に外されます（日本語が一覧に無ければ追加されます）。

インストールした KuzuKey は、新しい版を自動で取得し、サインインの直後に入れ替えます（設定アプリの「バージョン」で止められます。[docs/settings.md](docs/settings.md#自動アップデート)）。同じ画面の「アップデート確認」からは、自動アップデートが無効でも、管理者の許可を得てすぐに更新できます。

## ライセンス

KuzuKey は [MIT License](LICENSE) です。主に次のものを利用しています。全体の一覧と表示は [NOTICE.md](NOTICE.md) にあります。

- [azooKey-Windows](https://github.com/fkunn1326/azooKey-Windows) — MIT
- [AzooKeyKanaKanjiConverter](https://github.com/azooKey/AzooKeyKanaKanjiConverter) — MIT
- 変換辞書: [Mozc](https://github.com/google/mozc) の辞書（IPAdic などを含む）— BSD 3-Clause、[azooKey の辞書](https://github.com/ensan-hcl/azooKey_dictionary_storage) — Apache 2.0、[日本語版 Wikipedia](https://ja.wikipedia.org/) と [FineWeb-2](https://huggingface.co/datasets/HuggingFaceFW/fineweb-2)（ODC-By 1.0）から数えた単語と相性の点数 — **CC BY-SA 4.0**。インストーラーに同梱します
- 片仮名の読みで引く英単語: [JMdict](https://www.edrdg.org/wiki/index.php/JMdict-EDICT_Dictionary_Project)・[FrequencyWords](https://github.com/hermitdave/FrequencyWords)・[SCOWL](http://wordlist.aspell.net/)・[e2k](https://github.com/Patchethium/e2k) から作ったデータ — **CC BY-SA 4.0**（SCOWL の条文は、インストール先の `Dictionary-<版>\LICENSE.txt`）。インストーラーに同梱します
- 片仮名の日本語名で引くゲームタイトル: [Wikidata](https://www.wikidata.org/) — CC0。インストーラーに同梱します
- 苗字と下の名前: [JMnedict](https://www.edrdg.org/enamdict/enamdict_doc.html) から抜き出したデータ — **CC BY-SA 4.0**。インストーラーに同梱します
- [llama.cpp](https://github.com/ggml-org/llama.cpp) — MIT
- ニューラル変換のモデルとエンジン [Mitsume v1](https://github.com/sizumita/mitsume-engine)（sizumita 氏）— Apache License 2.0。モデルの辞書は [SudachiDict](https://github.com/WorksApplications/SudachiDict)（Apache License 2.0）と Mozc（BSD 3-Clause）から作られています。同梱せず、有効にしたときにダウンロードします
- [ku-nlp/gpt2-small-japanese-char](https://huggingface.co/ku-nlp/gpt2-small-japanese-char) のトークナイザーデータ — CC BY-SA 4.0
- 言い換え・翻訳のモデル [Hy-MT3-1.8B](https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF)（Tencent）— Apache License 2.0。同梱せず、有効にしたときにダウンロードします
- [Wiktionary 日本語版](https://ja.wiktionary.org/)・[日本語 WordNet](https://bond-lab.github.io/wnja/)・[Wikipedia 日本語版](https://ja.wikipedia.org/) から作った語釈データ — **CC BY-SA 4.0**（日本語 WordNet の部分は NICT のライセンス）。これらに無いよく使う語の一部は AI（Claude）が書いています。インストーラーに同梱します
- [IBM Plex Sans JP](https://github.com/IBM/plex) — SIL OFL 1.1

## プライバシー

変換は PC の中で行います。KuzuKey は、キー入力・変換履歴・テレメトリを外部に送信しません。

- ユーザー辞書の Google ドライブ同期（既定はオフ）を始めたときだけ、登録した単語（読み・語句・品詞・コメント）と、この PC のコンピューター名を、あなた自身の Google ドライブへ送ります。開発者のサーバーは通りません。KuzuKey が読み書きできるのは、自分で作った同期用のファイルだけです。ログインの許可は、この Windows のユーザーだけが読める形で暗号化して `%LOCALAPPDATA%\KuzuKey\` に保存します。
- 設定・ユーザー辞書・学習データは `%APPDATA%\KuzuKey\` に、予測候補に使う入力履歴は `%LOCALAPPDATA%\KuzuKey\history.json` に保存します。入力履歴の学習は設定アプリでオフにでき、内容も消去できます。設定アプリの「訂正の記録」をオンにしたときだけ（既定はオフ）、選び直した変換の読みと表記、入力のすぐ前後の文章（それぞれ 30 文字まで）を `%LOCALAPPDATA%\KuzuKey\corrections.jsonl` に残します。
- 不具合を調べるためのログを `%APPDATA%\KuzuKey\logs\` に残します（部品ごとに 1 ファイル 256 KB まで、古い分を 1 つ）。起動、変換サーバーの終了、警告、エラー、異常終了した場所だけで、入力した文字や変換候補は記録しません。管理者として動くアプリやサンドボックス内のアプリで起きたことは、残らないことがあります。
- 設定アプリの「バージョン」の「お問い合わせフォームを開く」から送ったときだけ、入力したお名前・メールアドレス・種別・内容と、KuzuKey と Windows の版を [Kagayoi Support](https://support.kagayoi.com) へ送ります。「ログを添付する」をオンにした場合は、KuzuKey の動作ログも送ります（オフが初期値で、送る前に中身を確認できます）。入力履歴は付けません。
- インストーラーは追加のファイルをダウンロードしません。
- ニューラル変換（既定は無効）を有効にすると、モデルを Hugging Face からダウンロードします。入力した文章は PC の中で処理し、外部へ送りません。モデル（約 630 MB）は `%LOCALAPPDATA%\KuzuKey\models\mitsume-v1\` に保存し、無効にしてもアンインストールしても残ります。
- 文章の言い換え（既定はオフ）をオンにすると、モデルを Hugging Face からダウンロードします。選んだ文章は PC の中で処理し、外部へ送らず、ログにも書きません。モデル（約 1.35 GB）は `%LOCALAPPDATA%\KuzuKey\models\` に保存し、オフにしてもアンインストールしても残ります。
- 画面表示に使う Microsoft Edge WebView2 の動作は、Microsoft の定めに従います。

## 謝辞

開発の支援先:

- [GitHub Sponsors (Miwa)](https://github.com/sponsors/ensan-hcl): 変換エンジンの開発者
- [Patreon (fkunn1326)](https://www.patreon.com/c/fkunn1326): Windows に移植した人

参考にしたもの:

- [OMAMA-Taioan/khiin-rs](https://github.com/OMAMA-Taioan/khiin-rs/tree/master/windows)
- [google/mozc](https://github.com/google/mozc/tree/master/src/win32/tip)
- [microsoft/Windows-classic-samples](https://github.com/microsoft/Windows-classic-samples/tree/main/Samples/Win7Samples/winui/input/tsf/textservice)
- [dec32/ajemi](https://github.com/dec32/ajemi)
- https://zenn.dev/mkpoli/scraps/6dc57fcd0335cf

関連プロジェクト:

- [azooKey/azooKey](https://github.com/azooKey/azooKey): iOS / iPadOS 向けの日本語キーボードアプリ
- [7ka-Hiira/fcitx5-hazkey](https://github.com/7ka-Hiira/fcitx5-hazkey): fcitx5 向けの Linux 版
