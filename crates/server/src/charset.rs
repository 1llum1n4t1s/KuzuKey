//! 変換候補に使う文字の範囲（`candidates.charset`）。

use encoding_rs::SHIFT_JIS;

/// 変換候補に使う文字の範囲。下へ行くほど狭い。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Charset {
    All,
    /// 異体字セレクターの付いた字を除く
    #[default]
    NoIvs,
    /// サロゲート ペアの字（U+10000 以降。異体字セレクターも）を除く
    NoSurrogate,
    /// Windows の Shift_JIS（CP932）にある字だけ
    ShiftJis,
    /// JIS X 0208 にある字だけ
    JisX0208,
    /// JIS X 0208 のうち、印刷標準字体でない字を除き、印刷標準字体の字を足したもの
    PrintStandard,
}

/// 表外漢字字体表の印刷標準字体のうち、JIS X 0208 に無い字。
const STANDARD_OUTSIDE_JIS_X_0208: &str =
    "俠俱剝吞啞噓嚙囊塡姸屛屢幷搔摑攢潑瀆焰瘦禱簞繡繫萊蔣蟬蠟軀鄧醬醱頰顚驒鷗鹼麴麵﨟𠮟";

/// JIS X 0208 の字のうち、印刷標準字体が別の字として定まっているもの。常用漢字・人名用漢字は入れない。
/// 「叱」は、印刷標準字体（𠮟）の語が辞書にほとんど無く、常用漢字表も同字とみなすので入れない。
const NOT_STANDARD: &str = "唖焔鴬鴎噛侠躯鹸麹屡繋蝋掻箪掴填顛涜嚢溌醗頬莱蒋醤騨攅呑倶剥嘘妍屏并蝉薮篭竃鯵梼涛迩蛎靭賎壷撹繍頴弯桝蝿諌頚潅侭欝渊畴潴筝餠麪盖葢蕚韭纒讎廐廏鈬鎗";

impl Charset {
    /// 設定ファイルの値。知らない値は None。
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "all" => Self::All,
            "no-ivs" => Self::NoIvs,
            "no-surrogate" => Self::NoSurrogate,
            "shift-jis" => Self::ShiftJis,
            "jis-x-0208" => Self::JisX0208,
            "print-standard" => Self::PrintStandard,
            _ => return None,
        })
    }

    /// `text` のすべての字が範囲に入るか。かなと ASCII は、どの範囲でも使える。
    pub fn allows(self, text: &str) -> bool {
        text.chars().all(|c| self.allows_char(c))
    }

    fn allows_char(self, c: char) -> bool {
        // ASCII・ひらがな・カタカナ・半角カタカナ
        if c.is_ascii() || matches!(c, '\u{3041}'..='\u{30FF}' | '\u{FF61}'..='\u{FF9F}') {
            return true;
        }
        match self {
            Self::All => true,
            Self::NoIvs => !matches!(c, '\u{E0100}'..='\u{E01EF}'),
            Self::NoSurrogate => c <= '\u{FFFF}',
            Self::ShiftJis => row(c).is_some(),
            Self::JisX0208 => in_jis_x_0208(c),
            Self::PrintStandard => {
                STANDARD_OUTSIDE_JIS_X_0208.contains(c)
                    || (in_jis_x_0208(c) && !NOT_STANDARD.contains(c))
            }
        }
    }
}

/// 13 区（NEC 特殊文字）と 89 区から後（IBM 拡張文字）は、CP932 だけにある。
fn in_jis_x_0208(c: char) -> bool {
    row(c).is_some_and(|row| row <= 84 && row != 13)
}

/// CP932 の全角の字の区。無い字は None。
fn row(c: char) -> Option<u32> {
    // Windows と JIS で Unicode への対応が違う字（波ダッシュなど）。どちらの字も同じ 1 区・2 区の字
    if matches!(c, '〜' | '‖' | '—' | '−' | '¢' | '£' | '¬') {
        return Some(1);
    }
    let mut buffer = [0; 4];
    let (bytes, _, missing) = SHIFT_JIS.encode(c.encode_utf8(&mut buffer));
    let &[lead, trail] = bytes.as_ref() else {
        return None;
    };
    if missing {
        return None;
    }
    let base: u8 = if lead < 0xA0 { 0x81 } else { 0xC1 };
    let pair = u32::from(lead.checked_sub(base)?);
    Some(pair * 2 + if trail < 0x9F { 1 } else { 2 })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORDER: [Charset; 6] = [
        Charset::All,
        Charset::NoIvs,
        Charset::NoSurrogate,
        Charset::ShiftJis,
        Charset::JisX0208,
        Charset::PrintStandard,
    ];

    #[test]
    fn each_range_allows_its_characters() {
        // 並びは ORDER と同じ
        for (text, expected) in [
            ("葛\u{E0100}", [true, false, false, false, false, false]),
            ("𠮷野家", [true, true, false, false, false, false]),
            ("👍", [true, true, false, false, false, false]),
            ("☀\u{FE0F}", [true, true, true, false, false, false]),
            ("髙橋", [true, true, true, true, false, false]),
            ("①", [true, true, true, true, false, false]),
            ("掴む", [true, true, true, true, true, false]),
            ("摑む", [true, true, true, false, false, true]),
            ("𠮟る", [true, true, false, false, false, true]),
            ("叱る", [true; 6]),
            ("漢字を、熙〜～—−", [true; 6]),
            ("ゔァｶﾞabc １Ａ", [true; 6]),
        ] {
            assert_eq!(
                ORDER.map(|charset| charset.allows(text)),
                expected,
                "{text}"
            );
        }
    }

    /// 除く字は、どれも JIS X 0208 の字（書き間違いを見つける）。
    #[test]
    fn tables_agree_with_jis_x_0208() {
        assert!(NOT_STANDARD.chars().all(in_jis_x_0208));
        assert!(!STANDARD_OUTSIDE_JIS_X_0208.chars().any(in_jis_x_0208));
    }
}
