# DESIGN.md

## 目的

Kuzukey は Windows の TSF（Text Services Framework）上で動く日本語 IME です。かな漢字変換には AzooKeyKanaKanjiConverter（ニューラル変換 Zenzai を含む）を使います。現在のコードは azooKey-Windows のソースを取り込んだもので、ここから作り直していきます（出典は `NOTICE.md`）。

## 構成要素

| 要素 | 成果物 | 責務 |
| --- | --- | --- |
| `crates/client` | `azookey_windows.dll`（x64・x86） | TSF テキストサービス。キー入力の処理、未確定文字列の編集、言語バーと入力モード |
| `crates/server` | `azookey-server.exe` | 変換サーバー。Swift の変換エンジンを FFI で呼び、候補を返す |
| `server-swift` | `azookey-server.dll` | AzooKeyKanaKanjiConverter のラッパー。辞書と絵文字辞書はサブモジュール |
| `engine` | （ビルド未接続） | AzooKeyKanaKanjiConverter（`6da8174`）の subtree。Swift ソースは移植の比較元で、現在の `server-swift` はまだ GitHub 上の本家（`Package.swift` で固定した古いコミット）を参照する |
| `engine/rust` | ライブラリ crate と `anco` CLI（ビルド未接続） | 変換エンジンの Rust 移植。ルートとは別の Cargo workspace。将来 server から Swift の代わりに使う |
| `crates/ui` | `ui.exe` | 候補ウィンドウと入力モード表示 |
| `crates/launcher` | `launcher.exe` | 設定のバックエンド（cpu/cuda/vulkan）に応じて `llama_*` を PATH に足し、server と ui を起動・監視 |
| `crates/shared` | ライブラリ | gRPC 定義と設定 `AppConfig` |
| `frontend` | Tauri 2 アプリ | 設定画面 |
| `installer` | `azookey-setup.exe` | Inno Setup による配布 |

## データの流れ

1. アプリ内で読み込まれた client がキー入力を受け、入力文字を server へ送る（`AppendText` など、`service.proto`）。
2. server は Swift エンジンで変換し、ひらがなと候補（`ComposingText`）を返す。
3. client は未確定文字列を描画し、候補の表示位置と内容を ui へ送る（`window.proto`）。
4. 確定時に client がアプリへ文字列を書き込む。

通信は tonic の gRPC を名前付きパイプ（`\\.\pipe\azookey_server`、`\\.\pipe\azookey_ui`）上で行います。設定は `%APPDATA%\Azookey\settings.json` に保存し、各プロセスが `AppConfig` で読みます。

## 設計判断

- **IME 本体を DLL とプロセスに分ける**: TSF の DLL は全アプリに読み込まれ、32 ビットアプリ用に x86 版も要ります。重い変換エンジンや GPU 依存（llama、Swift ランタイム）を別プロセスに置くことで、DLL を軽く保ち、エンジンの異常がアプリを落とさないようにしています。代わりに IPC の契約を 3 プロセスで揃える必要があります。
- **候補ウィンドウを別プロセス（ui）にする**: 描画を client から切り離し、UIAccess で前面表示するためです。
- **バックエンドの切り替えは launcher の PATH で行う**: llama の DLL を差し替えるだけでエンジン側のコードを変えずに CPU/CUDA/Vulkan を選べます。切り替えには再起動が要ります。
- **変換エンジンは Swift のまま FFI で使う**: 上流の AzooKeyKanaKanjiConverter をそのまま追従できる反面、ビルドに Swift for Windows が必要です。この依存をなくすため、最新版を `engine/rust` へ移植しています。同一性は Swift 版 `anco` の入出力を記録して Rust 版で再生して確かめ、同点候補の順序だけは辞書の出現順に固定します（決定記録は `engine/rust/DECISIONS.md`）。

## 不変条件

- client はパニックしない（全アプリに読み込まれるため、パニックはデスクトップ全体を不安定にする）。
- proto とパイプ名は client・server・ui で一致させる。
- x64 と x86 の DLL は同じソースから作り、両方を登録する。
