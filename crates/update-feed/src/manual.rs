#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Started,
    UpToDate,
    Busy,
    Network,
    Rejected,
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

    pub fn code(self) -> i32 {
        20 + self as i32
    }

    pub fn from_code(code: u32) -> Option<Outcome> {
        Outcome::ALL
            .into_iter()
            .find(|outcome| outcome.code() as u32 == code)
    }
}
