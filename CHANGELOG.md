# Changelog

このプロジェクトの利用者に見える変更を記録します。
形式は Keep a Changelog（https://keepachangelog.com/ja/1.1.0/）に、版番号は Semantic Versioning（https://semver.org/lang/ja/）に従います。

## [Unreleased]

### Added

- Zenzai（ニューラルかな漢字変換）を同梱しました。設定アプリで有効にできます（既定は無効）。CPU だけで動き、GPU（CUDA・Vulkan）には対応しません。モデルは zenz-v3-small（CC BY-SA 4.0）で、ライセンス表記は設定アプリの「このソフトについて」と `NOTICE.md` にあります。
- 版タグの push で、Sigilune（Certum SimplySign）による署名付きのインストーラーを作る workflow を追加しました。
- インストーラーが、利用者の入力方式の一覧に Kuzukey を追加し、アンインストールで外すようにしました。
- azooKey-Windows のソースを取り込み、Kuzukey として開発を始めました（出典とライセンスは `NOTICE.md`）。

### Changed

- 名前を Kuzukey に改めました。設定の場所は `%APPDATA%\Kuzukey`、IME の登録も新しくなり、旧 Azookey の設定と登録は引き継ぎません。旧版を入れている場合は、先にアンインストールしてください。
- 変換サーバーを Rust 製の変換エンジンに置き換えました。Swift ランタイムが不要になります。

### Fixed

- アンインストール時に IME の登録解除が途中で失敗し、カテゴリの登録が残る不具合を直しました。
- アンインストール・上書きインストールの前に、導入先で動いている launcher・変換サーバー・ui を止めるようにしました。他のアプリが読み込み中の IME の DLL は退避し、再起動時に削除します。アンインストールでは実行時に作られる `launch.vbs` と `ui.exe.WebView2` も消します。
- Visual C++ ランタイムの x64 版がインストールされないことがある不具合を直しました。
- 設定アプリをサイレントでインストール・アンインストールするようにしました。
- リモートデスクトップなど別のセッションがあると、候補ウィンドウ（ui）が起動時に終了する不具合を直しました。
