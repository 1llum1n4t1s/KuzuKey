use swift_utils::StringUtils;

use super::super::util::{element, to_isize};
use super::super::{Candidate, KanaKanjiConverter};
use crate::dictionary_management::entry::{CIDData, MIDData};
use crate::input_management::ComposingCount;
use crate::input_management::ComposingText;

struct Style {
    upper: u32,
    lower: u32,
    number: Option<u32>,
    upper_exceptions: &'static [(char, &'static str)],
    lower_exceptions: &'static [(char, &'static str)],
    only_alphabet: bool,
}

const STYLES: [Style; 13] = [
    Style {
        upper: 119_743,
        lower: 119_737,
        number: Some(120_734),
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: false,
    },
    Style {
        upper: 119_795,
        lower: 119_789,
        number: None,
        upper_exceptions: &[],
        lower_exceptions: &[('h', "ℎ")],
        only_alphabet: true,
    },
    Style {
        upper: 119_847,
        lower: 119_841,
        number: None,
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: true,
    },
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
    Style {
        upper: 119_951,
        lower: 119_945,
        number: None,
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: true,
    },
    Style {
        upper: 120_003,
        lower: 119_997,
        number: None,
        upper_exceptions: &[('C', "ℭ"), ('H', "ℌ"), ('I', "ℑ"), ('R', "ℜ"), ('Z', "ℨ")],
        lower_exceptions: &[],
        only_alphabet: true,
    },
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
    Style {
        upper: 120_107,
        lower: 120_101,
        number: None,
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: true,
    },
    Style {
        upper: 120_159,
        lower: 120_153,
        number: Some(120_754),
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: false,
    },
    Style {
        upper: 120_211,
        lower: 120_205,
        number: Some(120_764),
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: false,
    },
    Style {
        upper: 120_263,
        lower: 120_257,
        number: None,
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: true,
    },
    Style {
        upper: 120_315,
        lower: 120_309,
        number: None,
        upper_exceptions: &[],
        lower_exceptions: &[],
        only_alphabet: true,
    },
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
