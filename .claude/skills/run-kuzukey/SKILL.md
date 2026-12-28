---
name: run-kuzukey
description: KuzuKey（Windows の日本語 IME）の変換エンジンと設定アプリの画面をビルド・起動・実行し、かな漢字変換や設定画面の動作確認、スクリーンショット撮影、テストを行う。IME の登録・インストールはしない。
---

常用 PC では IME を登録せず、server も起動しない（名前付きパイプと設定が、導入済みの KuzuKey と重なるため）。
変換は、server に組み込むエンジン `engine/rust` を CLI の `anco` で単体実行して確かめる。
前提は Windows、Rust、PowerShell 7.4 以上。

## 変換する（まずこれ）

```powershell
pwsh -NoProfile -File scripts/Build-Dictionary.ps1
Set-Location engine/rust/app; cargo build --release; Set-Location ../../..
pwsh -NoProfile -File .claude/skills/run-kuzukey/driver.ps1
```

末尾に `OK` が出れば成功。任意の入力は次のように渡す。

```powershell
pwsh -NoProfile -File .claude/skills/run-kuzukey/driver.ps1 -Roman henkan -Top 3
pwsh -NoProfile -File .claude/skills/run-kuzukey/driver.ps1 -Text きょうはいいてんきですね
```

`anco` を直接呼ぶときは、環境変数 `RUST_ANYTHING_DICTIONARY_BUNDLE` に `target/dictionary` の絶対パスを入れる。

## 設定アプリの画面

`frontend` を vite の開発表示にして headless Chrome で開き、「ライブ変換」をオフにして前後を撮る。
Tauri の IPC は `settings.mjs` が模擬するので、実際の設定と常駐には触れない。画面は使用中のデスクトップに出ない。
前提は Bun、Chrome、`frontend/node_modules`（`package-lock.json` で導入済みのもの）。

```powershell
bun --no-env-file .claude/skills/run-kuzukey/settings.mjs
```

`OK` が出れば成功。画面は `%TEMP%\run-kuzukey\settings-before.png` と `settings-after.png`。
ほかの画面や項目を確かめるときは、`mockTauri` の応答と操作を足す。

## テスト

```powershell
cargo test -p update-feed
```

## 確かめられない範囲

TSF（`crates/client`）、候補ウィンドウ（`crates/ui`）、server との通信、設定アプリの Rust 側（`frontend/src-tauri`）、Zenzai の変換は、この手順では通らない。
IME の登録は `AGENTS.md` のとおり仮想マシンなどの専用環境で行う。
全体ビルドは `docs/agents/build-and-release.md`。
