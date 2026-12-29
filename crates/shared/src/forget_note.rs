//! 候補の記憶を消す操作（Delete キー・候補ウィンドウの×）の結果を、候補の行に添える説明。

use crate::proto::ForgetCandidateResponse;

pub const FORGOTTEN: &str = "記憶を消しました";
pub const NOT_LEARNED: &str = "学習していない候補です";
pub const FAILED: &str = "記憶を消せませんでした";

impl ForgetCandidateResponse {
    pub fn note(&self) -> &'static str {
        if self.failed {
            FAILED
        } else if self.forgotten {
            FORGOTTEN
        } else {
            NOT_LEARNED
        }
    }
}
