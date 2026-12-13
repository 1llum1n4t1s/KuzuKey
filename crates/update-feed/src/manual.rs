//! 「今すぐ更新」の結果。昇格した `launcher.exe --update-now` が終了コードで返し、設定アプリが読む。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// インストーラーを起動した。
    Started,
    UpToDate,
    /// 別の更新の処理が動いている。
    Busy,
    /// 配信元から取得できなかった。
    Network,
    /// 取得したインストーラーが検証を通らなかった。
    Rejected,
    /// 昇格や導入先の条件を満たさないか、インストーラーを起動できなかった。
    Failed,
}

impl Outcome {
    const ALL: [Outcome; 6] = [
        Outcome::Started,
        Outcome::UpToDate,
        Outcome::Busy,
        Outcome::Network,
        Outcome::Rejected,
        Outcome::Failed,
    ];

    /// 正常終了の 0 や panic の 101 と重ならない値にする。
    pub fn code(self) -> i32 {
        20 + self as i32
    }

    pub fn from_code(code: u32) -> Option<Outcome> {
        Outcome::ALL
            .into_iter()
            .find(|outcome| outcome.code() as u32 == code)
    }
}
