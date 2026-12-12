//! `Entry/CIDData.swift`

/// `enum CIDData`: よく使う品詞 ID（左・右文脈 ID）。
///
/// 元の case 名（日本語）をそのまま使う。BOS・EOS は Rust の命名規則に合わせて `Bos`・`Eos`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CIDData {
    Bos,
    記号,
    係助詞ハ,
    助動詞デス基本形,
    一般名詞,
    固有名詞,
    人名一般,
    人名姓,
    人名名,
    固有名詞組織,
    地名一般,
    数,
    Eos,
}

impl CIDData {
    /// `static var totalCount`
    pub const TOTAL_COUNT: i64 = 1319;

    /// `var cid`
    #[must_use]
    pub const fn cid(self) -> i64 {
        match self {
            Self::Bos => 0,
            Self::記号 => 5,
            Self::係助詞ハ => 261,
            Self::助動詞デス基本形 => 460,
            Self::一般名詞 => 1285,
            Self::固有名詞 => 1288,
            Self::人名一般 => 1289,
            Self::人名姓 => 1290,
            Self::人名名 => 1291,
            Self::固有名詞組織 => 1292,
            Self::地名一般 => 1293,
            Self::数 => 1295,
            Self::Eos => 1316,
        }
    }

    /// `static func isJoshi(cid:)`: 助詞の ID か。
    #[must_use]
    pub fn is_joshi(cid: i64) -> bool {
        (147..=368).contains(&cid)
    }
}
