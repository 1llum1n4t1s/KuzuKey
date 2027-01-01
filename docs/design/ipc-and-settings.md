# プロセス間の通信と設定の分担

## 通信

通信は tonic の gRPC を名前付きパイプ（`\\.\pipe\kuzukey_server_<セッション ID>`、`\\.\pipe\kuzukey_ui_<セッション ID>`）上で行います。パイプはサインインのセッションごとに分け、接続する側は作った側が同じセッションかを確かめます。client はつながらない間、キーをアプリに通します（IME がアプリを止めないため。入力中に接続が無くなったときだけ、最初の 1 キーは入力を終えるのに使います）。変換中の入力は server に全アプリで 1 つだけです。

client が応答を待つ時間には上限があります（応答しない server・ui のために、入力中のアプリを固めないため）。server は engine を使う要求を受け付けた順に処理し、client が待つのをやめた要求も行います（確定の学習を失わないため）。期限と打ち切った後の扱いは [client-connection.md](../agents/client-connection.md) にあります。

言い換え（`Rewrite`）は server streaming で、打鍵の変換を待たせないよう、engine を使う要求の順番には入れません。client が受信をやめると取り消しになります（[rewrite.md](rewrite.md)）。

ui から client へ戻る道は、言い換えの一覧と「置き換える」のクリック、変換候補の×だけです。gRPC ではなく、client が `SetCandidateRequest.choice`（×は `forget`）で渡した窓へのウィンドウメッセージです（[rewrite.md](rewrite.md)、[候補ウィンドウ](../agents/candidate-window.md)）。

## 設定

設定は `%APPDATA%\KuzuKey\settings.json` に保存し、server・ui・設定アプリが `AppConfig` で読みます。client はキー設定とライブ変換の設定を server に `GetClientConfig` で尋ねます（AppContainer のアプリに読み込まれた DLL は `%APPDATA%` を読めないため）。接続と入力の始まりは [client-connection.md](../agents/client-connection.md)、左文脈を送る条件は [settings-flow.md](../agents/settings-flow.md) にあります。ui は候補を出すたびに外観設定（フォント・配色）を読み直します。

## ユーザー辞書

ユーザー辞書（`user_dictionary.json`）は設定アプリと server（同期フォルダーか Google ドライブを介した他の端末との同期。[dictionary-sync.md](../agents/dictionary-sync.md)）が書き、server が読んで変換に使います。server は読んだ語を LOUDS にして `%APPDATA%\KuzuKey\user_dictionary_cache` に内容ごとのフォルダーで保存し、作れなければ動的辞書で引きます（ADR-033）。
