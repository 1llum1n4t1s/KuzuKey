pub mod auth;
pub mod drive;
pub mod http;
pub mod sync;
pub mod token;

#[cfg(test)]
mod fake;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    SignInRequired,
    InvalidResponse,
    Unavailable,
    StorageFull,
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

pub fn random_text(length: usize) -> std::io::Result<String> {
    let mut bytes = vec![0_u8; length];
    getrandom::fill(&mut bytes).map_err(|error| std::io::Error::other(error.to_string()))?;
    Ok(auth::base64_url(&bytes))
}
