//! ユーザー辞書を、同期フォルダーを介して Windows の端末同士で合わせる。
//!
//! 設計と守ることは `docs/agents/dictionary-sync.md`。server と設定アプリだけが使う（client の DLL には入れない）。

pub mod folder;
pub mod format;
pub mod model;
pub mod run;
pub mod status;
pub mod store;
