# Kuzukey

> [!NOTE]
> Kuzukey は [fkunn1326/azooKey-Windows](https://github.com/fkunn1326/azooKey-Windows) のソースを出発点にした、Windows 向けの日本語 IME です。名前は葛餅（くずもち）＋ key から。
> 現在のコードは azooKey-Windows のコピーで、ここから作り直していきます。出典とライセンスは [NOTICE.md](NOTICE.md) を参照してください。
> 以下は azooKey-Windows の README を、Kuzukey の名前に合わせて直したものです。azooKey の作者の許諾により、azooKey の名前は使わずに公開しています。

# Kuzukey for Windows

[AzooKeyKanaKanjiConverter](https://github.com/azooKey/AzooKeyKanaKanjiConverter)を利用したWindows版IMEです。

> [!WARNING]
> 現在開発中であるため、安定性や機能に関しては保証できません。使用する際は自己責任でお願いします。

# インストール方法
[Release](https://github.com/1llum1n4t1s/Kuzukey/releases)から`kuzukey-setup.exe`をダウンロードし、インストーラーを実行してください。インストールした利用者の入力方式の一覧（日本語）に Kuzukey が自動で追加され、アンインストール時に外されます（日本語が一覧に無ければ追加されます）。

# 機能

- [x] ライブ変換
- [x] Zenzaiを使用したニューラルかな漢字変換（CPU のみ。既定は無効で、設定で有効にします）

- [ ] 学習機能
- [ ] 辞書登録機能
- [ ] テーマ変更機能
- [ ] 辞書のインポート/エクスポート機能
- [ ] いい感じ変換
- [ ] 個人最適化システム
- [ ] 予測変換

# 設定

## 外観

設定アプリの「外観」で、候補ウィンドウと入力モードの表示に使うフォント・候補の文字の大きさ・配色（自動・ライト・ダーク。既定は自動で、Windows の設定に合わせます）を変えられます。既定のフォントは、インストーラーに同梱した IBM Plex Sans JP（SIL OFL 1.1）です。変更は、次に候補を出すときから反映されます。配色は設定アプリの窓にも同じように反映され、タイトルバーも窓の色に合わせます（Windows 11）。

## 変換

設定アプリの「変換」で、次の 2 つを設定できます。
- **ライブ変換**: 入力しながら変換結果を表示します。オフにすると、かなのまま入力し、Space キーで変換します（変換中の Esc で読みに戻ります）。次に入力を始めるときから反映されます（数秒かかることがあります）。
- **学習**: 確定した変換を覚えて、次からの変換に使います（既定はオン）。「入力履歴の消去」で、覚えた内容をすべて消せます。ユーザー辞書は消えません。

## ユーザー辞書

設定アプリの「ユーザー辞書」で、読み（ひらがな）・語句・品詞・コメントを登録・更新・削除できます。品詞は、名詞・固有名詞・人名・姓・名・地名・組織・短縮よみ（読みを入力すると語句に置き換わる）から選びます。登録内容は `%APPDATA%\Kuzukey\user_dictionary.json` に保存され、保存するとすぐに変換に使われます。

## キー設定

設定アプリの「キー設定」で、次の 2 つを選べます。変更は、次のキー入力から反映されます。

- キーテンプレート: 入力中の編集と変換に使うキー。Microsoft IME（既定）は F6〜F10 と Ctrl+U・I・O・P・T、ATOK は F6〜F10 と Ctrl+U・I・O・P・@（文字種の変換）に加えて Ctrl+M・N（確定）、Ctrl+H（前の文字を削除）、Ctrl+[（全文字削除）です。
- キーの割り当て（既定はオフ）: 無変換・変換は IME-オン/オフ、Ctrl+Space は IME-オン/オフ、Shift+Space は全角スペース（普段のスペースは半角）か IME-オン/オフを割り当てられます。

ストアアプリや Windows の検索などは設定ファイルを読めないため、変換サーバーを通して設定を受け取ります（変更の反映に数秒かかることがあります）。

## Zenzai

インストーラーにモデル（zenz-v3-small）を同梱しています。設定アプリの Zenzai のスイッチで有効にします。

### 変換プロファイル
設定で変換プロファイルを指定すると、プロファイルに応じた変換候補が表示されます。

### バックエンド
CPU だけで動きます。GPU（CUDA・Vulkan）には対応していません。

# コミュニティ

## 開発を支援する
- [GitHub Sponsors (Miwa)](https://github.com/sponsors/ensan-hcl): 変換エンジンの開発者
- [Patreon (fkunn1326)](https://www.patreon.com/c/fkunn1326): Windowsに移植した人

## 開発に参加する

### 開発環境のセットアップ

- [Rust](https://www.rust-lang.org/tools/install)
- [node.js](https://nodejs.org/en/download/)
- [inno setup](https://jrsoftware.org/isinfo.php)
- [CMake](https://cmake.org/download/) と [LLVM](https://releases.llvm.org/)（`libclang`。見つからないときは環境変数 `LIBCLANG_PATH`）: Zenzai の llama.cpp をビルドするため
- ターゲット `i686-pc-windows-msvc`（`rustup target add i686-pc-windows-msvc`）

### ビルド

#### リポジトリのクローン
```
git clone https://github.com/1llum1n4t1s/Kuzukey --recursive
```
`--recursive`オプションを付けて、サブモジュールも一緒にクローンしてください。

#### cargo-makeのインストール
```
cargo install --force cargo-make
```

#### ビルド
```
cargo make build [--debug/--release]
```
`--debug`オプションを付けるとデバッグビルド、`--release`オプションを付けるとリリースビルドになります。必ずどちらかを指定してください。

`build`フォルダーが作成され、ビルドされた実行ファイルが格納されます。

`launcher.exe`を管理者権限で実行すると、Kuzukeyの変換エンジンが起動します。

また、IMEを登録する際は以下のように`regsvr32.exe`を使用して登録する必要があります。
```c
regsvr32.exe "path/to/build/kuzukey_windows.dll" /s
regsvr32.exe "path/to/build/x86/kuzukey_windows.dll" /s
```
逆に登録を解除する場合は`/u`オプションを付けて実行してください。

#### 開発時のヒント
- 開発は仮想マシンまたは専用のPCで行うことを推奨します。IMEがクラッシュするとWindowsがフリーズする可能性があります。
- IMEを解除する際、IMEを使用中のアプリケーション（メモ帳など）を終了しないと、解除できないことがあります。

# 関連

- [azooKey/azooKey](https://github.com/azooKey/azooKey): iOS / iPadOS向けの日本語キーボードアプリ
- [7ka-Hiira/fcitx5-hazkey](https://github.com/7ka-Hiira/fcitx5-hazkey): fcitx5向けのLinux版azooKey
- [azooKey/AzookeyKanakanjiConverter](https://github.com/azooKey/AzooKeyKanaKanjiConverter): azooKeyの変換エンジン

# 参考
本プロジェクトの開発にあたり、以下のリソースを参考にしました。ありがとうございます！
- [OMAMA-Taioan/khiin-rs](https://github.com/OMAMA-Taioan/khiin-rs/tree/master/windows)
- [google/mozc](https://github.com/google/mozc/tree/master/src/win32/tip)
- [microsoft/Windows-classic-samples](https://github.com/microsoft/Windows-classic-samples/tree/main/Samples/Win7Samples/winui/input/tsf/textservice)
- [dec32/ajemi](https://github.com/dec32/ajemi)
- https://zenn.dev/mkpoli/scraps/6dc57fcd0335cf
