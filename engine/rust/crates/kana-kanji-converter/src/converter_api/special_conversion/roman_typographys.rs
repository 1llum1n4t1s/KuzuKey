//! `ConverterAPI/SpecialConversion/RomanTypographys.swift`

use swift_utils::StringUtils;

use super::super::util::{element, to_isize};
use super::super::{Candidate, KanaKanjiConverter};
use crate::dictionary_management::entry::{CIDData, MIDData};
use crate::input_management::ComposingCount;
use crate::input_management::ComposingText;

/// 1 つの装飾文字の変換表（`UnicodeScalar` ごとに写す）
struct Style {
    /// 大文字（`A`...`Z`）に足す値
    upper: u32,
    /// 小文字（`a`...`z`）に足す値
    lower: u32,
    /// 数字（`0`...`9`）に足す値。`None` は数字をそのまま残す
    number: Option<u32>,
    /// 大文字の例外
    upper_exceptions: &'static [(char, &'static str)],
    /// 小文字の例外
    lower_exceptions: &'static [(char, &'static str)],
    /// 英字だけの入力のときだけ作る
    only_alphabet: bool,
}

const STYLES: [Style; 13] = [
    // 𝐁𝐎𝐋𝐃
    Style {
        upper: 119_743,
        lower: 119_737,
        number: Some(120_734),
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: false,
    },
    // 𝐼𝑇𝐴𝐿𝐼𝐶
    Style {
        upper: 119_795,
        lower: 119_789,
        number: None,
        upper_exceptions: &[],
        lower_exceptions: &[('h', "ℎ")],
        only_alphabet: true,
    },
    // 𝑩𝑶𝑳𝑫𝑰𝑻𝑨𝑳𝑰𝑪
    Style {
        upper: 119_847,
        lower: 119_841,
        number: None,
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: true,
    },
    // 𝒮𝒸𝓇𝒾𝓅𝓉
    Style {
        upper: 119_899,
        lower: 119_893,
        number: None,
        upper_exceptions: &[
            ('B', "ℬ"),
            ('E', "ℰ"),
            ('F', "ℱ"),
            ('H', "ℋ"),
            ('I', "ℐ"),
            ('L', "ℒ"),
            ('M', "ℳ"),
            ('R', "ℛ"),
        ],
        lower_exceptions: &[('e', "ℯ"), ('g', "ℊ"), ('o', "ℴ")],
        only_alphabet: true,
    },
    // 𝓑𝓸𝓵𝓭𝓢𝓬𝓻𝓲𝓹𝓽
    Style {
        upper: 119_951,
        lower: 119_945,
        number: None,
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: true,
    },
    // 𝔉𝔯𝔞𝔨𝔱𝔲𝔯
    Style {
        upper: 120_003,
        lower: 119_997,
        number: None,
        upper_exceptions: &[('C', "ℭ"), ('H', "ℌ"), ('I', "ℑ"), ('R', "ℜ"), ('Z', "ℨ")],
        lower_exceptions: &[],
        only_alphabet: true,
    },
    // 𝕕𝕠𝕦𝕓𝕝𝕖𝕊𝕥𝕣𝕦𝕔𝕜
    Style {
        upper: 120_055,
        lower: 120_049,
        number: Some(120_744),
        upper_exceptions: &[
            ('C', "ℂ"),
            ('H', "ℍ"),
            ('N', "ℕ"),
            ('P', "ℙ"),
            ('Q', "ℚ"),
            ('R', "ℝ"),
            ('Z', "ℤ"),
        ],
        lower_exceptions: &[],
        only_alphabet: false,
    },
    // 𝕭𝖔𝖑𝖉𝕱𝖗𝖆𝖐𝖙𝖚𝖗
    Style {
        upper: 120_107,
        lower: 120_101,
        number: None,
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: true,
    },
    // 𝖲𝖺𝗇𝗌𝖲𝖾𝗋𝗂𝖿
    Style {
        upper: 120_159,
        lower: 120_153,
        number: Some(120_754),
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: false,
    },
    // 𝗦𝗮𝗻𝘀𝗦𝗲𝗿𝗶𝗳𝗕𝗼𝗹𝗱
    Style {
        upper: 120_211,
        lower: 120_205,
        number: Some(120_764),
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: false,
    },
    // 𝘚𝘢𝘯𝘴𝘚𝘦𝘳𝘪𝘧𝘐𝘵𝘢𝘭𝘪𝘤
    Style {
        upper: 120_263,
        lower: 120_257,
        number: None,
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: true,
    },
    // 𝙎𝙖𝙣𝙨𝙎𝙚𝙧𝙞𝙛𝘽𝙤𝙡𝙙𝙄𝙩𝙖𝙡𝙞𝙘
    Style {
        upper: 120_315,
        lower: 120_309,
        number: None,
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: true,
    },
    // 𝙼𝚘𝚗𝚘𝚜𝚙𝚊𝚌𝚎
    Style {
        upper: 120_367,
        lower: 120_361,
        number: Some(120_774),
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: false,
    },
];

fn convert_scalar(style: &Style, scalar: char) -> String {
    let shifted = |offset: u32| {
        // INFALLIBLE: 元の `UnicodeScalar(_)!`。ここの範囲はすべて有効なスカラー。
        char::from_u32(u32::from(scalar) + offset).map_or_else(String::new, |c| c.to_string())
    };
    if scalar.is_ascii_uppercase() {
        if let Some((_, replaced)) = style.upper_exceptions.iter().find(|(c, _)| *c == scalar) {
            return (*replaced).to_owned();
        }
        return shifted(style.upper);
    }
    if scalar.is_ascii_lowercase() {
        if let Some((_, replaced)) = style.lower_exceptions.iter().find(|(c, _)| *c == scalar) {
            return (*replaced).to_owned();
        }
        return shifted(style.lower);
    }
    if scalar.is_ascii_digit()
        && let Some(offset) = style.number
    {
        return shifted(offset);
    }
    scalar.to_string()
}

impl KanaKanjiConverter {
    /// `typographicalCandidates(_:)`: 装飾文字に変換した結果を返す関数。
    #[must_use]
    pub fn typographical_candidates(&self, input_data: &ComposingText) -> Vec<Candidate> {
        let string = input_data.convert_target().to_katakana();
        let strings = Self::typographical_letters(&string);
        strings
            .into_iter()
            .map(|text| {
                Candidate::simple(
                    text.clone(),
                    -15.0,
                    ComposingCount::InputCount(to_isize(input_data.input().len())),
                    MIDData::一般.mid(),
                    vec![element(
                        text,
                        string.clone(),
                        CIDData::固有名詞.cid(),
                        MIDData::一般.mid(),
                        -15.0,
                    )],
                )
            })
            .collect()
    }

    /// `typographicalLetters(from:)`: 装飾文字を実際に作る部分。
    fn typographical_letters(text: &str) -> Vec<String> {
        if !text.only_roman_alphabet_or_number() {
            return Vec::new();
        }
        let only_roman_alphabet = text.only_roman_alphabet();
        STYLES
            .iter()
            .filter(|style| !style.only_alphabet || only_roman_alphabet)
            .map(|style| text.chars().map(|c| convert_scalar(style, c)).collect())
            .collect()
    }
}
