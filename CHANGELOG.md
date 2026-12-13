# Changelog

このプロジェクトの利用者に見える変更を記録します。
形式は Keep a Changelog（https://keepachangelog.com/ja/1.1.0/）に、版番号は Semantic Versioning（https://semver.org/lang/ja/）に従います。

## [Unreleased]

### Added

- azooKey-Windows のソースを取り込み、Kuzukey として開発を始めました（出典とライセンスは `NOTICE.md`）。

### Changed

- 変換サーバーを Rust 製の変換エンジンに置き換えました。Swift ランタイムが不要になります。

### Removed

- インストーラーから Zenzai（ニューラルかな漢字変換）と llama のバックエンド（CPU・CUDA・Vulkan）を外しました。設定の変換プロファイルとバックエンドは現在反映されません。
