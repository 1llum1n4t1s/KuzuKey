//! 変換エンジンと、入力中の状態。

use std::path::{Path, PathBuf};

use kana_kanji_converter::converter_api::convert_request_options::{Metadata, ZenzaiMode};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::{
    Candidate, ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode,
    TypoCorrectionMode, ZenzaiV3DependentMode, ZenzaiVersionDependentMode,
};
use kana_kanji_converter::dictionary_management::learning_memory::LearningConfig;
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::composing_text::ComposingText;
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
    /// 直前に返した候補の (表示した文字列, `corresponding_count`, 候補)。確定した候補の学習と `ShrinkText` に使う
    last_candidates: Vec<(String, i32, Candidate)>,
    /// まだファイルに書いていない学習があるか
    learning_unsaved: bool,
    /// 学習の保存を予約したか
    save_requested: bool,
}

/// 学習に使う最大の記憶数
const MAX_MEMORY_COUNT: i64 = 65536;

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
            last_candidates: Vec::new(),
            learning_unsaved: false,
            save_requested: false,
        };
        if let Some(directory) = engine.learning_directory() {
            if let Err(error) = std::fs::create_dir_all(&directory) {
                eprintln!("Failed to create the learning directory: {error}");
            }
        }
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
        self.last_candidates.clear();
    }

    /// 入力全体を確定する。確定した候補を学習してから、入力を空にする。
    pub fn commit_text(&mut self, committed_text: &str, index: i32) {
        self.learn(committed_text, None, index);
        // 学習した内容が、同じ入力の次の変換に反映されるよう、前の変換の結果を捨てる
        if !committed_text.is_empty() && self.learning_enabled() {
            self.converter.stop_composition();
        }
        self.clear_text();
    }

    /// 設定と辞書のあるフォルダー（`%APPDATA%\KuzuKey`）。設定ファイルが無いテストでは None。
    fn data_directory(&self) -> Option<&Path> {
        self.paths.settings_file.as_deref().and_then(Path::parent)
    }

    fn learning_directory(&self) -> Option<PathBuf> {
        self.data_directory()
            .map(|directory| directory.join("learning"))
    }

    fn learning_enabled(&self) -> bool {
        self.settings.learning && self.learning_directory().is_some()
    }

    /// 直前に返した候補のうち、確定した文字列のものを学習する。見つからなければ何もしない。
    /// `index` は、確定した候補の位置。同じ文字列の候補が複数あっても、選んだものを学習する。
    fn learn(&mut self, committed_text: &str, offset: Option<i32>, index: i32) {
        if committed_text.is_empty() || !self.learning_enabled() {
            return;
        }
        let chosen = usize::try_from(index)
            .ok()
            .and_then(|index| self.last_candidates.get(index))
            .filter(|(text, _, _)| text == committed_text);
        let found = chosen
            .or_else(|| {
                self.last_candidates.iter().find(|(text, wire, _)| {
                    text == committed_text && offset.is_none_or(|o| *wire == o)
                })
            })
            .or_else(|| {
                self.last_candidates
                    .iter()
                    .find(|(text, _, _)| text == committed_text)
            })
            .map(|(_, _, candidate)| candidate.clone());
        if let Some(candidate) = found {
            self.converter.update_learning_data(&candidate);
            self.learning_unsaved = true;
        }
    }

    /// 学習の保存を予約する必要があるか。true を返したら、呼び出し側が後で `save_learning` を呼ぶ。
    pub fn request_save(&mut self) -> bool {
        let request = self.learning_unsaved && !self.save_requested;
        self.save_requested |= request;
        request
    }

    /// まだ書いていない学習をファイルに保存する。学習データ全体を書き直すので、確定のたびには行わない。
    pub fn save_learning(&mut self) {
        self.save_requested = false;
        if std::mem::take(&mut self.learning_unsaved) {
            self.converter.commit_update_learning_data();
        }
    }

    /// 設定ファイルの場所（テストでは None）。
    pub fn settings_file(&self) -> Option<PathBuf> {
        self.paths.settings_file.clone()
    }

    /// 学習した入力履歴を消す。
    pub fn reset_learning(&mut self) {
        let Some(directory) = self.learning_directory() else {
            return;
        };
        // まだ一度も変換していないと、エンジンは記憶の場所を知らない
        self.converter.update_learning_config(LearningConfig {
            learning_type: LearningType::InputAndOutput,
            max_memory_count: MAX_MEMORY_COUNT,
            memory_url: Some(directory),
        });
        self.converter.reset_memory();
        self.learning_unsaved = false;
        self.converter.stop_composition();
    }

    /// 先頭を確定して、残りを変換する。`committed_text` は確定する候補の文字列（学習に使う）。
    pub fn shrink_text(
        &mut self,
        offset: i32,
        committed_text: &str,
        index: i32,
    ) -> proto::ComposingText {
        self.learn(committed_text, Some(offset), index);
        let count = shrink_count(
            self.last_candidates
                .iter()
                .map(|(_, wire, candidate)| (*wire, &candidate.composing_count)),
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
        let used_context = self.uses_context();
        if let Some(path) = &self.paths.settings_file {
            self.settings.load(path);
        }
        // 切り替わる前の文脈は、別の文書のものかもしれないので使わない
        if self.uses_context() != used_context {
            self.context.clear();
        }
        self.load_user_dictionary();
    }

    /// 左文脈を使うか（Zenzai で変換するか）。
    pub fn uses_context(&self) -> bool {
        cfg!(feature = "zenzai") && self.settings.enable && shared::cpu_supports_zenzai()
    }

    #[cfg(test)]
    pub(crate) fn context(&self) -> &str {
        &self.context
    }

    /// ユーザー辞書を読み直す。ファイルが無ければ空、壊れていれば今の辞書のまま。
    fn load_user_dictionary(&mut self) {
        let Some(path) = self
            .data_directory()
            .map(|directory| directory.join(shared::user_dictionary::FILENAME))
        else {
            return;
        };
        let dictionary = match std::fs::read(&path) {
            Ok(bytes) => match shared::user_dictionary::UserDictionary::parse(&bytes) {
                Some(dictionary) => dictionary,
                None => {
                    eprintln!("Failed to parse the user dictionary");
                    return;
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(error) => {
                eprintln!("Failed to read the user dictionary: {error}");
                return;
            }
        };
        let (words, shortcuts) = crate::user_words::elements(&dictionary);
        self.converter
            .import_dynamic_user_dictionary(words, shortcuts);
    }

    /// 途中で panic して中身が半端になったかもしれない状態を捨てる。
    pub fn reset_after_panic(&mut self) {
        self.clear_text();
        self.converter.stop_composition();
    }

    fn options(&self) -> ConvertRequestOptions {
        let zenzai_mode = if self.uses_context() {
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
            if self.learning_enabled() {
                LearningType::InputAndOutput
            } else {
                LearningType::Nothing
            },
            MAX_MEMORY_COUNT,
            false,
            self.learning_directory()
                .unwrap_or_else(|| PathBuf::from("./test")),
            PathBuf::from("./test"),
            self.text_replacer.clone(),
            None,
            zenzai_mode,
            true,
            false,
            TypoCorrectionMode::Automatic,
            Some(Metadata::new("KuzuKey for Windows")),
        )
    }

    fn convert(&mut self) -> proto::ComposingText {
        let options = self.options();
        let hiragana = self.composing_text.convert_target().to_string();
        let result = self
            .converter
            .request_candidates(&self.composing_text, &options);

        let mut suggestions: Vec<proto::Suggestion> = Vec::new();
        self.last_candidates.clear();

        for candidate in &result.main_results {
            let text = construct_candidate_string(candidate, &hiragana);
            // 同じ文字列の候補は、最初のものだけを返す
            if suggestions.iter().any(|s| s.text == text) {
                continue;
            }

            let mut after = self.composing_text.clone();
            after.prefix_complete(&candidate.composing_count);
            let corresponding_count = wire_count(&self.composing_text, &after);

            self.last_candidates
                .push((text.clone(), corresponding_count, candidate.clone()));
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
