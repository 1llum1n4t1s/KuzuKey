//! `ConverterAPI/SpecialConversion/EmailAddress.swift`

use swift_utils::{Character, StringUtils, characters};

use super::super::util::{element, has_prefix_string, join, to_isize};
use super::super::{Candidate, KanaKanjiConverter};
use crate::PValue;
use crate::dictionary_management::entry::MIDData;
use crate::input_management::ComposingCount;
use crate::input_management::ComposingText;

const DOMAINS: [&str; 21] = [
    "@gmail.com",
    "@icloud.com",
    "@yahoo.co.jp",
    "@au.com",
    "@docomo.ne.jp",
    "@excite.co.jp",
    "@ezweb.ne.jp",
    "@googlemail.com",
    "@hotmail.co.jp",
    "@hotmail.com",
    "@i.softbank.jp",
    "@live.jp",
    "@me.com",
    "@mineo.jp",
    "@nifty.com",
    "@outlook.com",
    "@outlook.jp",
    "@softbank.ne.jp",
    "@yahoo.ne.jp",
    "@ybb.ne.jp",
    "@ymobile.ne.jp",
];

impl KanaKanjiConverter {
    /// `toEmailAddressCandidates(_:)`: 入力が@で終わる場合に、メアドのような候補を追加する関数
    #[must_use]
    pub fn to_email_address_candidates(&self, input_data: &ComposingText) -> Vec<Candidate> {
        let convert_target: Vec<Character> = characters(input_data.convert_target());
        let Some(at_index) = convert_target.iter().rposition(|c| c.as_str() == "@") else {
            return Vec::new();
        };
        let id = join(convert_target.get(..at_index).unwrap_or_default());
        let domain_prefix = join(convert_target.get(at_index + 1..).unwrap_or_default());
        if !(id.is_english_sentence() || id.is_empty()) {
            return Vec::new();
        }
        let base_value: PValue = if id.is_empty() { -20.0 } else { -13.0 };
        let string = input_data.convert_target().to_katakana();
        let mut results: Vec<Candidate> = Vec::new();
        for (i, domain) in DOMAINS.iter().enumerate() {
            if has_prefix_string(domain, &format!("@{domain_prefix}")) {
                let address = format!("{id}{domain}");
                results.push(Candidate::new(
                    address.clone(),
                    base_value - i as PValue,
                    ComposingCount::InputCount(to_isize(input_data.input().len())),
                    MIDData::一般.mid(),
                    vec![element(
                        address,
                        string.clone(),
                        0,
                        MIDData::一般.mid(),
                        base_value - i as PValue,
                    )],
                    true,
                    false,
                ));
            }
        }
        results
    }
}
