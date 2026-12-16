//! 配信元の最新版を確かめる部分。launcher の自動アップデートと、設定アプリの「アップデート確認」で使う。
//! client の DLL には入れない（`shared` に置かないのはそのため）。

pub mod feed;
pub mod http;
pub mod installed;
pub mod manual;
pub mod version;

/// 試験用の feature が付いているか。昇格する launcher が、意図しない混入をビルドで止めるのに使う。
pub const TEST_BUILD: bool = cfg!(feature = "update-test");
