//! `ConverterAPI/SpecialConversion/Unicode.swift`

use swift_utils::StringUtils;

use super::super::util::{drop_first, element, has_prefix_string, parse_int_radix16, to_isize};
use super::super::{Candidate, KanaKanjiConverter};
use crate::dictionary_management::entry::MIDData;
use crate::input_management::ComposingCount;
use crate::input_management::ComposingText;

impl KanaKanjiConverter {
    /// `unicodeCandidates(_:)`: unicode文字列`"uxxxx, Uxxxx, u+xxxx, U+xxxx"`を対応する記号に変換する関数
    #[must_use]
    pub fn unicode_candidates(&self, input_data: &ComposingText) -> Vec<Candidate> {
        let value0: crate::PValue = -10.0;
        let string = input_data.convert_target().to_katakana();
        for prefix in ["u", "U", "u+", "U+"] {
            if !has_prefix_string(&string, prefix) {
                continue;
            }
            let prefix_count = swift_utils::characters(prefix).len();
            if let Some(number) = parse_int_radix16(&drop_first(&string, prefix_count))
                && let Some(unicode_scalar) = u32::try_from(number).ok().and_then(char::from_u32)
            {
                let character = unicode_scalar.to_string();
                return vec![Candidate::simple(
                    character.clone(),
                    value0,
                    ComposingCount::InputCount(to_isize(input_data.input().len())),
                    MIDData::一般.mid(),
                    vec![element(character, string, 0, MIDData::一般.mid(), value0)],
                )];
            }
        }
        Vec::new()
    }
}
