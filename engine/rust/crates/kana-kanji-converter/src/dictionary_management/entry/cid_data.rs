//! `Entry/CIDData.swift`

use std::sync::OnceLock;

use super::mozc_cids::MOZC_CIDS;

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

    /// Mozc だけにある細かい品詞の最初の番号。1319 は本家の表に予備の行があるので使わない。
    pub const FIRST_EXTENDED: i64 = Self::TOTAL_COUNT + 1;

    /// Mozc だけにある細かい品詞の、性質が同じ品詞 ID（`FIRST_EXTENDED` から先の番号の順）
    fn extended() -> &'static [i64] {
        static EXTENDED: OnceLock<Vec<i64>> = OnceLock::new();
        EXTENDED.get_or_init(|| {
            MOZC_CIDS
                .iter()
                .filter(|&&cid| cid < 0)
                .map(|&cid| i64::from(!cid))
                .collect()
        })
    }

    /// 品詞 ID の総数。`FIRST_EXTENDED` から先は、Mozc だけにある細かい品詞。
    #[must_use]
    pub fn extended_count() -> usize {
        Self::FIRST_EXTENDED as usize + Self::extended().len()
    }

    /// 品詞の性質（助詞か、文節を作るかなど）を調べるときの ID。`FIRST_EXTENDED` 未満はそのまま返す。
    #[must_use]
    pub fn base(cid: i64) -> i64 {
        if cid < Self::FIRST_EXTENDED {
            return cid;
        }
        usize::try_from(cid - Self::FIRST_EXTENDED)
            .ok()
            .and_then(|index| Self::extended().get(index).copied())
            .unwrap_or(cid)
    }

    /// Mozc の品詞 ID ごとの品詞 ID
    #[must_use]
    pub fn from_mozc() -> Vec<i64> {
        let mut next = Self::FIRST_EXTENDED;
        MOZC_CIDS
            .iter()
            .map(|&cid| {
                if cid >= 0 {
                    return i64::from(cid);
                }
                next += 1;
                next - 1
            })
            .collect()
    }

    /// `static func isJoshi(cid:)`: 助詞の ID か。
    #[must_use]
    pub fn is_joshi(cid: i64) -> bool {
        (147..=368).contains(&Self::base(cid))
    }
}
