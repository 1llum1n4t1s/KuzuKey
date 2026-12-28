//! Google ドライブに直接つないで、ユーザー辞書を同期する。
//!
//! 形式と印は iPhone 版と同じ。設計と守ることは `docs/agents/dictionary-sync.md`。server と設定アプリだけが使う
//! （client の DLL には入れない）。

pub mod auth;
pub mod drive;
pub mod http;
pub mod sync;
pub mod token;

#[cfg(test)]
mod fake;

/// 通信と許可の失敗。中身は記録しない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// 許可が無いか、取り消された。もう一度ログインしてもらう。
    SignInRequired,
    InvalidResponse,
    /// つながらない・Google が一時的に応じられない。
    Unavailable,
    StorageFull,
    /// その他の状態コード。
    Status(u32),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Failure::SignInRequired => "もう一度 Google にログインしてください",
            Failure::StorageFull => "Google ドライブの空き容量が足りません",
            Failure::InvalidResponse | Failure::Unavailable | Failure::Status(_) => {
                "Google ドライブにつながりませんでした"
            }
        })
    }
}

impl std::error::Error for Failure {}

/// 推測できない文字列のもと（`length` バイトの乱数の base64url）。
///
/// # Errors
/// 乱数を作れないとき。
pub fn random_text(length: usize) -> std::io::Result<String> {
    let mut bytes = vec![0_u8; length];
    getrandom::fill(&mut bytes).map_err(|error| std::io::Error::other(error.to_string()))?;
    Ok(auth::base64_url(&bytes))
}
