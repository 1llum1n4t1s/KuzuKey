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
- [ ] Zenzaiを使用したニューラルかな漢字変換（変換エンジンを Rust に移したため、現在のバージョンでは無効。対応準備中）

- [ ] 学習機能
- [ ] 辞書登録機能
- [ ] テーマ変更機能
- [ ] 辞書のインポート/エクスポート機能
- [ ] いい感じ変換
- [ ] 個人最適化システム
- [ ] 予測変換

# 設定

## Zenzai

現在のバージョンでは Zenzai が無効なため、以下の設定は変換に反映されません。

### 変換プロファイル
設定で変換プロファイルを指定すると、プロファイルに応じた変換候補が表示されます。

### バックエンド
以下の3種類のバックエンドをサポートしています。

- **CPU**: 動作が非常に遅いため、非推奨です。
- **CUDA**: NvidiaのGPU専用。[CUDA Toolkit 12系](https://developer.nvidia.com/cuda-downloads)をインストールする必要があります。
- **Vulkan**: GPUのドライバーに標準で含まれているため、追加のインストールは不要です。

# コミュニティ

## 開発を支援する
- [GitHub Sponsors (Miwa)](https://github.com/sponsors/ensan-hcl): 変換エンジンの開発者
- [Patreon (fkunn1326)](https://www.patreon.com/c/fkunn1326): Windowsに移植した人

## 開発に参加する

### 開発環境のセットアップ

- [Rust](https://www.rust-lang.org/tools/install)
- [node.js](https://nodejs.org/en/download/)
- [inno setup](https://jrsoftware.org/isinfo.php)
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
