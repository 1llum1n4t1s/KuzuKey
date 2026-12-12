//! `ConverterAPI/SpecialConversion/CommaSeparatedNumber.swift`

use swift_utils::{Character, StringUtils, characters};

use super::super::util::{element, is_ascii_digit_character, join, split_characters, to_isize};
use super::super::{Candidate, KanaKanjiConverter};
use crate::dictionary_management::entry::{CIDData, MIDData};
use crate::input_management::ComposingCount;
use crate::input_management::ComposingText;

impl KanaKanjiConverter {
    /// `commaSeparatedNumberCandidates(_:)`
    #[must_use]
    pub fn comma_separated_number_candidates(&self, input_data: &ComposingText) -> Vec<Candidate> {
        let mut text: Vec<Character> = characters(input_data.convert_target());
        if text.is_empty() {
            return Vec::new();
        }

        let mut negative = false;
        if text.first().map(Character::as_str) == Some("-") {
            negative = true;
            text.remove(0);
        }
        let parts = split_characters(&join(&text), ".", false);
        if parts.len() > 2
            || !parts.iter().all(|part| {
                let chars = characters(part);
                !chars.is_empty() && chars.iter().all(is_ascii_digit_character)
            })
        {
            return Vec::new();
        }
        let Some(integer_part) = parts.first() else {
            return Vec::new();
        };
        let integer_chars = characters(integer_part);
        if integer_chars.len() <= 3 {
            return Vec::new();
        }

        let reversed: Vec<&Character> = integer_chars.iter().rev().collect();
        let mut formatted = String::new();
        for (i, ch) in reversed.iter().enumerate() {
            if i > 0 && i % 3 == 0 {
                formatted.push(',');
            }
            formatted.push_str(ch.as_str());
        }
        let integer_string: String = characters(&formatted)
            .iter()
            .rev()
            .map(Character::as_str)
            .collect();
        let mut result = format!("{}{}", if negative { "-" } else { "" }, integer_string);
        if let [_, fractional] = parts.as_slice() {
            result.push('.');
            result.push_str(fractional);
        }

        let ruby = input_data.convert_target().to_katakana();
        vec![Candidate::simple(
            result.clone(),
            -10.0,
            ComposingCount::InputCount(to_isize(input_data.input().len())),
            MIDData::一般.mid(),
            vec![element(
                result,
                ruby,
                CIDData::固有名詞.cid(),
                MIDData::一般.mid(),
                -10.0,
            )],
        )]
    }
}
