//! 読みを実際に変換して、登録しなくてもその表記が出るかを確かめる。

use std::path::{Path, PathBuf};

use kana_kanji_converter::converter_api::convert_request_options::{RequestQuery, ZenzaiMode};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::{
    ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode, TypoCorrectionMode,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::{ComposingText, InputStyle};

use crate::to_hiragana;

pub struct Converter {
    converter: KanaKanjiConverter,
    options: ConvertRequestOptions,
}

impl Converter {
    pub fn new(dictionary: &Path) -> Self {
        let mut options = ConvertRequestOptions::new(
            1,
            PredictionMode::Disabled,
            PredictionMode::Disabled,
            KeyboardLanguage::JaJP,
            false,
            false,
            false,
            // 学習もユーザー辞書も使わないので、次の 2 つの場所は読み書きしない
            LearningType::Nothing,
            0,
            false,
            PathBuf::new(),
            PathBuf::new(),
            TextReplacer::empty(),
            Some(Vec::new()),
            ZenzaiMode::off(),
            false,
            false,
            TypoCorrectionMode::Disabled,
            None,
        );
        options.request_query = RequestQuery::PerfectMatch;
        Self {
            converter: KanaKanjiConverter::with_dictionary_url(dictionary, false),
            options,
        }
    }

    /// 読みを変換した先頭の候補が `word` か
    pub fn gives(&mut self, reading: &str, word: &str) -> bool {
        let mut text = ComposingText::default();
        text.insert_str_at_cursor_position(&to_hiragana(reading), &InputStyle::Direct);
        let candidates = self.converter.request_candidates(&text, &self.options);
        self.converter.stop_composition();
        candidates
            .main_results
            .first()
            .is_some_and(|candidate| candidate.text == word)
    }
}
