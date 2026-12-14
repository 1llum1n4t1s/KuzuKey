# KuzuKey

**KuzuKey** は、[AzooKeyKanaKanjiConverter](https://github.com/azooKey/AzooKeyKanaKanjiConverter) を Rust に移植した変換エンジン（ニューラルかな漢字変換 **Zenzai** を含む）を使う、Windows 向けの日本語 IME です。[fkunn1326/azooKey-Windows](https://github.com/fkunn1326/azooKey-Windows) のソースを出発点にしています。

> 🍡 名前は葛餅（くずもち）＋ Key から。

このプロジェクトは、azooKey 本家・Microsoft・azooKey-Windows のいずれの公式プロジェクトでもなく、独立して開発しています。azooKey の作者の許諾により、azooKey の名前は使わずに公開しています。

## なぜ作り直すのか

azooKey-Windows のコードを引き継ぎながら、次の方針で作り直しています。

- **Swift ランタイムを不要にする**: 変換エンジンを Rust に移植し、変換サーバーから直接呼びます。
- **IME 本体を軽く保つ**: 全アプリに読み込まれる DLL と、重い変換エンジンや候補ウィンドウを別のプロセスに分け、エンジンの異常がアプリを落とさないようにします。
- **Zenzai を追加の導入なしで使えるようにする**: CPU だけで動く形で組み込み、モデルをインストーラーに同梱します。

## アーキテクチャ概要

```
各アプリのプロセス内: kuzukey_windows.dll（TSF テキストサービス、x64 / x86）
    │
    │  gRPC（名前付きパイプ）
    ├──▶ kuzukey-server.exe   かな漢字変換（engine/rust + Zenzai）、学習、ユーザー辞書
    └──▶ ui.exe               候補ウィンドウ・入力モード表示（WebView2）

launcher.exe   server と ui を起動・監視（昇格した --update は自動アップデート）
設定アプリ     Tauri 2。%APPDATA%\KuzuKey\ の設定とユーザー辞書を書き込む
```

構成と設計判断の理由は [DESIGN.md](DESIGN.md)、エンジン移植の決定記録は [engine/rust/DECISIONS.md](engine/rust/DECISIONS.md) を参照してください。

## リポジトリ構成

| パス | 内容 |
|---|---|
| `crates/client/` | TSF テキストサービス（`kuzukey_windows.dll`） |
| `crates/server/` | 変換サーバー（`kuzukey-server.exe`） |
| `crates/ui/` | 候補ウィンドウ・入力モード表示（`ui.exe`） |
| `crates/launcher/` | server と ui の起動・監視（`launcher.exe`） |
| `crates/shared/` | gRPC 定義と設定 |
| `engine/` | AzooKeyKanaKanjiConverter の subtree と辞書のサブモジュール |
| `engine/rust/` | 変換エンジンの Rust 移植 |
| `frontend/` | Tauri 2 の設定アプリ |
| `installer/` | Inno Setup スクリプト |
| `.github/workflows/` | CI（Windows の全体ビルド）と署名付きインストーラーの作成 |

## 現在のステータス

🚧 開発中です。安定性や機能は保証できないため、自己責任で使ってください。インストーラーは [kuzukey-setup-1.0.0.exe](https://kuzukey.kagayoi.com/1.0.0/kuzukey-setup-1.0.0.exe) からダウンロードできます（[ソースからビルド](#開発)もできます）。

- [x] ライブ変換
- [x] Zenzai を使ったニューラルかな漢字変換（CPU のみ。既定は無効）
- [x] 学習機能
- [x] ユーザー辞書
- [x] 配色・フォントの変更
- [x] キー設定（Microsoft IME / ATOK）
- [x] 辞書のインポート・エクスポート
- [x] 予測変換（変換候補に混ぜて表示）

各機能の使い方は [docs/settings.md](docs/settings.md)、変更点は [CHANGELOG.md](CHANGELOG.md) を参照してください。

## インストール

ダウンロードしたインストーラー（ソースからビルドした場合は `build\kuzukey-setup.exe`）を実行します。インストールした利用者の入力方式の一覧（日本語）に KuzuKey が追加され、アンインストール時に外されます（日本語が一覧に無ければ追加されます）。

インストールした KuzuKey は、新しい版を自動で取得し、次のサインイン時に入れ替えます（設定アプリの「全般」で止められます。[docs/settings.md](docs/settings.md#自動アップデート)）。設定アプリの「バージョン」の「アップデート確認」からは、自動アップデートが無効でも、管理者の許可を得てすぐに更新できます。

## 開発

### 必要なもの

- [Rust](https://www.rust-lang.org/tools/install) とターゲット `i686-pc-windows-msvc`（`rustup target add i686-pc-windows-msvc`）
- [PowerShell 7](https://learn.microsoft.com/powershell/scripting/install/installing-powershell-on-windows)（`pwsh`）: `cargo make` のスクリプトを実行するため
- [Node.js 22.22 以降](https://nodejs.org/en/download/)
- [Inno Setup 7](https://jrsoftware.org/isdl.php)（6.7 以降でもコンパイルできます）
- [CMake](https://cmake.org/download/) と [LLVM](https://releases.llvm.org/)（`libclang`。見つからないときは環境変数 `LIBCLANG_PATH`）: Zenzai の llama.cpp をビルドするため

### ビルド

```
git clone https://github.com/1llum1n4t1s/KuzuKey --recursive
cd KuzuKey
cargo install --force cargo-make
cd frontend
npm install
cd ..
cargo make build --release
```

`--release` を省くとデバッグビルドになります（`--debug` は指定できません）。成果物は `build` フォルダーに集まります。

### インストーラーを使わずに試す

`build\launcher.exe` を実行すると変換エンジンが起動します（開発ビルドの候補ウィンドウは、管理者権限で実行したときだけ UIAccess を持ちます）。IME は管理者権限で登録します（解除は `/u` を追加します）。

```
regsvr32.exe "path\to\build\kuzukey_windows.dll" /s
regsvr32.exe "path\to\build\x86\kuzukey_windows.dll" /s
```

- IME の異常で Windows が固まることがあるため、仮想マシンか専用の PC で確かめてください。
- IME を使用中のアプリ（メモ帳など）を終了しないと、解除できないことがあります。

## ライセンス

KuzuKey は [MIT License](LICENSE) です。主に次のものを利用しています。全体の一覧と表示は [NOTICE.md](NOTICE.md) にあります。

- [azooKey-Windows](https://github.com/fkunn1326/azooKey-Windows) — MIT
- [AzooKeyKanaKanjiConverter](https://github.com/azooKey/AzooKeyKanaKanjiConverter) — MIT
- [llama.cpp](https://github.com/ggml-org/llama.cpp) — MIT
- Zenzai モデル [zenz-v3-small](https://huggingface.co/Miwa-Keita/zenz-v3-small-gguf)（Miwa-Keita 氏）— **CC BY-SA 4.0**。インストーラーに同梱します
- [ku-nlp/gpt2-small-japanese-char](https://huggingface.co/ku-nlp/gpt2-small-japanese-char) のトークナイザーデータ — CC BY-SA 4.0
- [IBM Plex Sans JP](https://github.com/IBM/plex) — SIL OFL 1.1

## プライバシー

変換は PC の中で行います。KuzuKey は、キー入力・変換履歴・テレメトリを外部に送信しません。

- 設定・ユーザー辞書・入力履歴は `%APPDATA%\KuzuKey\` に保存します。入力履歴の学習は設定アプリでオフにでき、内容も消去できます。
- インストール時に Visual C++ ランタイムや WebView2 ランタイムが無い場合は、Microsoft からダウンロードします。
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
