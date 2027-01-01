# ログ

配布版のログは `shared::log`（`%APPDATA%\KuzuKey\logs`）に残します。残すエラーは `shared::log_error!`（client は `tracing::warn!`・`error!`）で書きます。

- IME なので、入力した文字や変換候補を本文に引用符なしで入れないでください。引用符の中は伏せられ、panic は場所だけを書きます。
- 昇格しているプロセスでは書きません。ログの場所は利用者が書き換えられるためです。
