//! `ConverterAPI/SpecialConversion/TimeExpression.swift`

use swift_utils::characters;

use super::super::util::{
    drop_first, element, is_ascii_digit_character, join, parse_int, prefix_string, suffix_string,
    to_isize, unwrap_or_trap,
};
use super::super::{Candidate, KanaKanjiConverter};
use crate::dictionary_management::entry::{CIDData, MIDData};
use crate::input_management::ComposingCount;
use crate::input_management::ComposingText;

impl KanaKanjiConverter {
    /// `convertToTimeExpression(_:)`
    #[must_use]
    pub fn convert_to_time_expression(&self, input_data: &ComposingText) -> Vec<Candidate> {
        let mut candidates: Vec<Candidate> = Vec::new();
        let number_string = input_data.convert_target();

        // Check if all chars are digit.
        let chars = characters(number_string);
        if chars.iter().any(|c| !is_ascii_digit_character(c)) {
            return Vec::new();
        }
        let make = |time_expression: String| {
            Candidate::simple(
                time_expression.clone(),
                -10.0,
                ComposingCount::SurfaceCount(to_isize(chars.len())),
                MIDData::一般.mid(),
                vec![element(
                    time_expression,
                    number_string,
                    CIDData::固有名詞.cid(),
                    MIDData::一般.mid(),
                    -10.0,
                )],
            )
        };
        if chars.len() == 3 {
            // INFALLIBLE: 全部が ASCII の数字なので `Int` に読める。
            let first_digit = unwrap_or_trap(parse_int(&prefix_string(number_string, 1)));
            let last_two_digits = unwrap_or_trap(parse_int(&suffix_string(number_string, 2)));
            if (0..=9).contains(&first_digit) && (0..=59).contains(&last_two_digits) {
                candidates.push(make(format!("{first_digit}:{last_two_digits:02}")));
            }
        } else if chars.len() == 4 {
            // INFALLIBLE: 全部が ASCII の数字なので `Int` に読める。
            let first_two_digits = unwrap_or_trap(parse_int(&prefix_string(number_string, 2)));
            let last_two_digits = unwrap_or_trap(parse_int(&suffix_string(number_string, 2)));
            if (0..=24).contains(&first_two_digits) && (0..=59).contains(&last_two_digits) {
                candidates.push(make(format!("{first_two_digits:02}:{last_two_digits:02}")));
            }
        }
        let _ = (drop_first, join);
        candidates
    }
}
