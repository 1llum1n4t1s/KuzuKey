//! `Entry/MIDData.swift`

/// `enum MIDData`: よく使う意味 ID。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MIDData {
    Bos,
    Eos,
    一般,
    数,
    英単語,
    小さい数字,
    年,
    絵文字,
    人名姓,
    人名名,
    組織,
}

impl MIDData {
    /// `static var totalCount`
    pub const TOTAL_COUNT: i64 = 503;

    /// `var mid`
    #[must_use]
    pub const fn mid(self) -> i64 {
        match self {
            Self::Bos | Self::Eos => 500,
            Self::一般 => 501,
            Self::人名姓 => 344,
            Self::人名名 => 370,
            Self::組織 => 378,
            Self::年 => 237,
            Self::英単語 => 40,
            Self::数 => 452,
            Self::小さい数字 => 361,
            Self::絵文字 => 501, // 元のコメント: 502を追加する
        }
    }
}
