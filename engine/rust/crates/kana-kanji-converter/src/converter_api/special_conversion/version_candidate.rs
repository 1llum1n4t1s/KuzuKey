//! `ConverterAPI/SpecialConversion/VersionCandidate.swift`

use swift_utils::StringUtils;

use super::super::util::{element, same_string};
use super::super::{Candidate, ConvertRequestOptions, KanaKanjiConverter};
use crate::dictionary_management::entry::{CIDData, MIDData};
use crate::input_management::ComposingCount;
use crate::input_management::ComposingText;

impl KanaKanjiConverter {
    /// `toVersionCandidate(_:options:)`: バージョン情報を表示する関数。
    #[must_use]
    pub fn to_version_candidate(
        &self,
        input_data: &ComposingText,
        options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        if same_string(&input_data.convert_target().to_katakana(), "バージョン")
            && let Some(metadata) = &options.metadata
        {
            let version_string = &metadata.version_string;
            return vec![Candidate::new(
                version_string.clone(),
                -30.0,
                ComposingCount::InputCount(super::super::util::to_isize(input_data.input().len())),
                MIDData::一般.mid(),
                vec![element(
                    version_string.clone(),
                    input_data.convert_target().to_katakana(),
                    CIDData::固有名詞.cid(),
                    MIDData::一般.mid(),
                    -30.0,
                )],
                true,
                false,
            )];
        }
        Vec::new()
    }
}
