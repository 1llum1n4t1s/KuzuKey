//! 変換エンジンと、入力中の状態。

use std::path::{Path, PathBuf};

use kana_kanji_converter::converter_api::convert_request_options::{Metadata, ZenzaiMode};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::{
    ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode,
    TypoCorrectionMode, ZenzaiV3DependentMode, ZenzaiVersionDependentMode,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::composing_text::{ComposingCount, ComposingText};
use kana_kanji_converter::input_management::InputStyle;
use kana_kanji_converter_default_dictionary::{
    converter_with_dictionary_directory, text_replacer_with_emoji_dictionary_file,
};
use shared::proto;

use crate::candidate::{construct_candidate_string, shrink_count, wire_count};
use crate::settings::ZenzaiSettings;

/// server が起動時に読むファイルの場所。
#[derive(Clone, Debug)]
pub struct EnginePaths {
    pub dictionary_directory: PathBuf,
    pub emoji_dictionary_file: PathBuf,
    pub zenzai_weight_file: PathBuf,
    pub settings_file: Option<PathBuf>,
}

impl EnginePaths {
    /// 配布物の配置（実行ファイルと同じフォルダーに辞書がある）。
    pub fn in_directory(directory: &Path, settings_file: Option<PathBuf>) -> Self {
        Self {
            dictionary_directory: directory.join("Dictionary"),
            emoji_dictionary_file: directory
                .join("EmojiDictionary")
                .join("emoji_all_E15.1.txt"),
            zenzai_weight_file: directory.join("zenz.gguf"),
            settings_file,
        }
    }
}

pub struct Engine {
    converter: KanaKanjiConverter,
    composing_text: ComposingText,
    context: String,
    settings: ZenzaiSettings,
    text_replacer: TextReplacer,
    paths: EnginePaths,
    /// 直前に返した候補の (`corresponding_count`, エンジンの件数)
    candidate_counts: Vec<(i32, ComposingCount)>,
}

impl Engine {
    /// 辞書を読み込み、1 回変換して温める。
    ///
    /// # Errors
    /// 辞書のフォルダーが無いとき。
    pub fn new(paths: EnginePaths) -> Result<Self, String> {
        if !paths.dictionary_directory.is_dir() {
            return Err(format!(
                "dictionary directory not found: {}",
                paths.dictionary_directory.display()
            ));
        }
        if !paths.emoji_dictionary_file.is_file() {
            eprintln!(
                "emoji dictionary not found: {}",
                paths.emoji_dictionary_file.display()
            );
        }
        if !cfg!(feature = "zenzai") {
            println!("This build does not include Zenzai");
        }

        let mut engine = Self {
            converter: converter_with_dictionary_directory(&paths.dictionary_directory, true),
            composing_text: ComposingText::default(),
            context: String::new(),
            settings: ZenzaiSettings::default(),
            text_replacer: text_replacer_with_emoji_dictionary_file(
                paths.emoji_dictionary_file.clone(),
            ),
            paths,
            candidate_counts: Vec::new(),
        };
        engine.load_config();
        engine.append_text("a");
        engine.clear_text();

        Ok(engine)
    }

    pub fn append_text(&mut self, text: &str) -> proto::ComposingText {
        self.composing_text
            .insert_str_at_cursor_position(text, &InputStyle::Roman2Kana);
        self.convert()
    }

    pub fn remove_text(&mut self) -> proto::ComposingText {
        self.composing_text.delete_backward_from_cursor_position(1);
        self.convert()
    }

    pub fn move_cursor(&mut self, offset: i32) -> proto::ComposingText {
        self.composing_text
            .move_cursor_from_cursor_position(offset as isize);
        self.convert()
    }

    pub fn clear_text(&mut self) {
        self.composing_text = ComposingText::default();
        self.candidate_counts.clear();
    }

    /// 先頭を確定して、残りを変換する。
    pub fn shrink_text(&mut self, offset: i32) -> proto::ComposingText {
        let count = shrink_count(
            &self.candidate_counts,
            offset,
            self.composing_text.input().len(),
        );
        self.composing_text.prefix_complete(&count);
        self.convert()
    }

    /// カーソルより左の文章のうち、最後の段落を文脈にする。
    pub fn set_context(&mut self, context: &str) {
        self.context = context
            .split('\r')
            .rfind(|s| !s.is_empty())
            .unwrap_or_default()
            .to_string();
    }

    pub fn load_config(&mut self) {
        if let Some(path) = &self.paths.settings_file {
            self.settings.load(path);
        }
    }

    /// 途中で panic して中身が半端になったかもしれない状態を捨てる。
    pub fn reset_after_panic(&mut self) {
        self.clear_text();
        self.converter.stop_composition();
    }

    fn options(&self) -> ConvertRequestOptions {
        let zenzai_mode =
            if cfg!(feature = "zenzai") && self.settings.enable && shared::cpu_supports_zenzai() {
                ZenzaiMode::on(
                    self.paths.zenzai_weight_file.clone(),
                    1,
                    true,
                    None,
                    ZenzaiVersionDependentMode::V3(ZenzaiV3DependentMode {
                        profile: Some(self.settings.profile.clone()),
                        left_side_context: Some(self.context.clone()),
                        ..Default::default()
                    }),
                )
            } else {
                ZenzaiMode::off()
            };

        ConvertRequestOptions::new(
            10,
            PredictionMode::AutoMix,
            PredictionMode::Disabled,
            KeyboardLanguage::JaJP,
            false,
            false,
            false,
            LearningType::Nothing,
            65536,
            false,
            PathBuf::from("./test"),
            PathBuf::from("./test"),
            self.text_replacer.clone(),
            None,
            zenzai_mode,
            true,
            false,
            TypoCorrectionMode::Automatic,
            Some(Metadata::new("Kuzukey for Windows")),
        )
    }

    fn convert(&mut self) -> proto::ComposingText {
        let options = self.options();
        let hiragana = self.composing_text.convert_target().to_string();
        let result = self
            .converter
            .request_candidates(&self.composing_text, &options);

        let mut suggestions: Vec<proto::Suggestion> = Vec::new();
        self.candidate_counts.clear();

        for candidate in &result.main_results {
            let text = construct_candidate_string(candidate, &hiragana);
            // 同じ文字列の候補は、最初のものだけを返す
            if suggestions.iter().any(|s| s.text == text) {
                continue;
            }

            let mut after = self.composing_text.clone();
            after.prefix_complete(&candidate.composing_count);
            let corresponding_count = wire_count(&self.composing_text, &after);

            self.candidate_counts
                .push((corresponding_count, candidate.composing_count.clone()));
            suggestions.push(proto::Suggestion {
                text,
                subtext: after.convert_target().to_string(),
                corresponding_count,
            });
        }

        proto::ComposingText {
            hiragana,
            suggestions,
        }
    }
}
