//! `ConverterAPI/Session/AncoSession.swift`
//!
//! 元の `AncoSession` は `KanaKanjiConverter`（参照型）を共有して持つ。Rust では `AncoSession` が所有し、
//! `converter()`・`converter_mut()` で取り出す。

use std::path::{Path, PathBuf};
use std::time::Instant;

use swift_utils::character::swift_lowercased;
use swift_utils::{Character, StringUtils, characters};

use super::super::util::{drop_first, drop_last, join, same_string, suffix_string, to_isize};
use super::super::{
    Candidate, ConvertRequestOptions, KanaKanjiConverter, PredictionMode, RequestQuery,
    ZenzaiV2DependentMode, ZenzaiV3DependentMode, ZenzaiVersionDependentMode,
};
use super::anco_session_request::{AncoSessionRequest, SpecialInput};
use crate::conversion_algorithms::zenzai::zenz::zenzai_typo_candidate_generator::{
    ExperimentalTypoCorrectionConfig, ZenzaiTypoCandidate,
};
use crate::dictionary_management::entry::{CIDData, DicdataElement, MIDData};
use crate::input_management::{ComposingText, InputElement, InputPiece, InputStyle};

/// `AncoSession.InputUserDictionaryItem`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputUserDictionaryItem {
    pub word: String,
    pub reading: String,
    pub hint: Option<String>,
}

/// `AncoSession.Action`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    CandidatesUpdated,
    PageUpdated,
    StateCleared,
    Saved,
    HelpRequested,
    ConfigUpdated,
    Quit,
    NoAction,
}

/// `AncoSession.ExecutionResult`
#[derive(Clone, Debug)]
pub struct ExecutionResult {
    pub action: Action,
    pub submitted_command: AncoSessionRequest,
    pub executed_command: AncoSessionRequest,
    pub composing_text: ComposingText,
    pub left_side_context: String,
    pub right_side_context: String,
    pub candidates: Vec<Candidate>,
    pub displayed_candidates: Vec<Candidate>,
    pub displayed_candidate_start_index: isize,
    pub page: isize,
    pub histories: Vec<AncoSessionRequest>,
    pub message: Option<String>,
    pub elapsed_time: Option<f64>,
    pub predictive_input_time: Option<f64>,
    pub entropy: Option<f64>,
}

/// `AncoSession.TypoCorrectionResult`
#[derive(Clone, Debug)]
pub struct TypoCorrectionResult {
    pub candidates: Vec<ZenzaiTypoCandidate>,
    pub elapsed_time: f64,
}

/// `AncoSession.CandidateView`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CandidateView {
    Main,
    Prediction,
}

impl CandidateView {
    const fn raw_value(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Prediction => "prediction",
        }
    }

    fn from_raw_value(raw_value: &str) -> Option<Self> {
        match raw_value {
            "main" => Some(Self::Main),
            "prediction" => Some(Self::Prediction),
            _ => None,
        }
    }
}

/// `AncoSession.SessionError`
#[derive(Debug)]
pub enum SessionError {
    InvalidCandidateIndex(isize),
    InvalidConfigKey(String),
    InvalidConfigValue { key: String, value: String },
    HistoryDumpFailed(PathBuf, std::io::Error),
    UserDictionaryFileReadFailed(PathBuf, std::io::Error),
    UserDictionaryDecodeFailed(PathBuf, String),
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidCandidateIndex(index) => {
                write!(
                    f,
                    "Candidate index {index} is not available for the current context."
                )
            }
            Self::InvalidConfigKey(key) => write!(f, "Unknown config key: {key}"),
            Self::InvalidConfigValue { key, value } => {
                write!(f, "Invalid config value for {key}: {value}")
            }
            Self::HistoryDumpFailed(url, error) => write!(
                f,
                "Failed to dump command history to {}: {error}",
                url.display()
            ),
            Self::UserDictionaryFileReadFailed(url, error) => write!(
                f,
                "Failed to read user dictionary file at {}: {error}",
                url.display()
            ),
            Self::UserDictionaryDecodeFailed(url, error) => write!(
                f,
                "Failed to decode user dictionary file at {}: {error}",
                url.display()
            ),
        }
    }
}

impl std::error::Error for SessionError {}

/// `struct AncoSession`
pub struct AncoSession {
    converter: KanaKanjiConverter,
    request_options_state: ConvertRequestOptions,
    input_style: InputStyle,
    display_top_n: isize,
    view: CandidateView,
    debug_possible_nexts: bool,
    initial_request_options_state: ConvertRequestOptions,
    initial_input_style: InputStyle,
    initial_display_top_n: isize,
    initial_view: CandidateView,
    did_experience_segment_edition: bool,

    composing_text: ComposingText,
    last_candidates: Vec<Candidate>,
    last_main_candidates: Vec<Candidate>,
    last_prediction_candidates: Vec<Candidate>,
    left_side_context: String,
    right_side_context: String,
    page: isize,
    histories: Vec<AncoSessionRequest>,
}

impl AncoSession {
    /// `init(converter:requestOptions:inputStyle:displayTopN:view:debugPossibleNexts:userDictionaryItems:)`
    #[must_use]
    pub fn new(
        converter: KanaKanjiConverter,
        request_options: ConvertRequestOptions,
        input_style: InputStyle,
        display_top_n: isize,
        view: &str,
        debug_possible_nexts: bool,
        user_dictionary_items: &[InputUserDictionaryItem],
    ) -> Self {
        let view = CandidateView::from_raw_value(view).unwrap_or(CandidateView::Main);
        let mut right_side_context = String::new();
        if let ZenzaiVersionDependentMode::V3(mode) =
            &request_options.zenzai_mode.version_dependent_mode
        {
            right_side_context = mode.right_side_context.clone().unwrap_or_default();
        }
        let mut session = Self {
            converter,
            request_options_state: request_options.clone(),
            input_style: input_style.clone(),
            display_top_n,
            view,
            debug_possible_nexts,
            initial_request_options_state: request_options,
            initial_input_style: input_style,
            initial_display_top_n: display_top_n,
            initial_view: view,
            did_experience_segment_edition: false,
            composing_text: ComposingText::default(),
            last_candidates: Vec::new(),
            last_main_candidates: Vec::new(),
            last_prediction_candidates: Vec::new(),
            left_side_context: String::new(),
            right_side_context,
            page: 0,
            histories: Vec::new(),
        };

        if !user_dictionary_items.is_empty() {
            let user_dictionary: Vec<DicdataElement> = user_dictionary_items
                .iter()
                .map(|item| {
                    super::super::util::element(
                        item.word.clone(),
                        item.reading.to_katakana(),
                        CIDData::固有名詞.cid(),
                        MIDData::一般.mid(),
                        -10.0,
                    )
                })
                .collect();
            session
                .converter
                .import_dynamic_user_dictionary(user_dictionary, Vec::new());
        }
        session
    }

    /// `parseUserDictionaryItems(from:)`
    ///
    /// # Errors
    /// 読めない・JSON として解釈できないとき。
    pub fn parse_user_dictionary_items(
        url: Option<&Path>,
    ) -> Result<Vec<InputUserDictionaryItem>, SessionError> {
        let Some(url) = url else {
            return Ok(Vec::new());
        };
        let data = std::fs::read(url).map_err(|error| {
            SessionError::UserDictionaryFileReadFailed(url.to_path_buf(), error)
        })?;
        let decode = |data: &[u8]| -> Result<Vec<InputUserDictionaryItem>, String> {
            let value: serde_json::Value =
                serde_json::from_slice(&crate::file_system::decode_json_bytes(data)?)
                    .map_err(|error| error.to_string())?;
            let items = value.as_array().ok_or("not an array")?;
            items
                .iter()
                .map(|item| {
                    let word = item
                        .get("word")
                        .and_then(serde_json::Value::as_str)
                        .ok_or("word")?;
                    let reading = item
                        .get("reading")
                        .and_then(serde_json::Value::as_str)
                        .ok_or("reading")?;
                    let hint = match item.get("hint") {
                        None | Some(serde_json::Value::Null) => None,
                        Some(serde_json::Value::String(hint)) => Some(hint.clone()),
                        Some(_) => return Err("hint".to_owned()),
                    };
                    Ok(InputUserDictionaryItem {
                        word: word.to_owned(),
                        reading: reading.to_owned(),
                        hint,
                    })
                })
                .collect()
        };
        decode(&data)
            .map_err(|error| SessionError::UserDictionaryDecodeFailed(url.to_path_buf(), error))
    }

    /// `memoryDirectoryURL`
    #[must_use]
    pub fn memory_directory_url(&self) -> &Path {
        &self.request_options_state.memory_directory_url
    }

    /// 持っている `KanaKanjiConverter`
    #[must_use]
    pub const fn converter(&self) -> &KanaKanjiConverter {
        &self.converter
    }

    /// 持っている `KanaKanjiConverter`
    pub const fn converter_mut(&mut self) -> &mut KanaKanjiConverter {
        &mut self.converter
    }

    /// `composingText`
    #[must_use]
    pub const fn composing_text(&self) -> &ComposingText {
        &self.composing_text
    }

    /// `lastCandidates`
    #[must_use]
    pub fn last_candidates(&self) -> &[Candidate] {
        &self.last_candidates
    }

    /// `lastMainCandidates`
    #[must_use]
    pub fn last_main_candidates(&self) -> &[Candidate] {
        &self.last_main_candidates
    }

    /// `lastPredictionCandidates`
    #[must_use]
    pub fn last_prediction_candidates(&self) -> &[Candidate] {
        &self.last_prediction_candidates
    }

    /// `leftSideContext`
    #[must_use]
    pub fn left_side_context(&self) -> &str {
        &self.left_side_context
    }

    /// `rightSideContext`
    #[must_use]
    pub fn right_side_context(&self) -> &str {
        &self.right_side_context
    }

    /// `page`
    #[must_use]
    pub const fn page(&self) -> isize {
        self.page
    }

    /// `histories`
    #[must_use]
    pub fn histories(&self) -> &[AncoSessionRequest] {
        &self.histories
    }

    /// `recordHistory(_:)`
    pub fn record_history(&mut self, command: AncoSessionRequest) {
        self.histories.push(command);
    }

    /// `execute(_:)`
    ///
    /// # Errors
    /// 候補の添字・設定の鍵や値が不正なとき、履歴を書き出せないとき。
    pub fn execute(
        &mut self,
        submitted_command: AncoSessionRequest,
    ) -> Result<ExecutionResult, SessionError> {
        self.histories.push(submitted_command.clone());

        match submitted_command.clone() {
            AncoSessionRequest::Quit => Ok(self.make_result(
                Action::Quit,
                submitted_command.clone(),
                submitted_command,
                None,
                None,
                None,
                None,
            )),

            AncoSessionRequest::DeleteBackward => {
                if self.composing_text.is_empty() {
                    let mut chars = characters(&self.left_side_context);
                    chars.pop();
                    self.left_side_context = join(&chars);
                    return Ok(self.make_result(
                        Action::NoAction,
                        submitted_command.clone(),
                        submitted_command,
                        None,
                        None,
                        None,
                        None,
                    ));
                }
                if !self.composing_text.is_at_end_index() {
                    let count = to_isize(characters(self.composing_text.convert_target()).len())
                        - self.composing_text.convert_target_cursor_position();
                    let _ = self.composing_text.move_cursor_from_cursor_position(count);
                    self.did_experience_segment_edition = false;
                }
                self.composing_text.delete_backward_from_cursor_position(1);
                Ok(
                    self.update_candidates(
                        submitted_command.clone(),
                        submitted_command,
                        None,
                        None,
                    ),
                )
            }

            AncoSessionRequest::ClearComposition => {
                self.reset();
                Ok(self.make_result(
                    Action::StateCleared,
                    submitted_command.clone(),
                    submitted_command,
                    Some("composition is stopped".to_owned()),
                    None,
                    None,
                    None,
                ))
            }

            AncoSessionRequest::NextPage => {
                self.page += 1;
                Ok(self.make_result(
                    Action::PageUpdated,
                    submitted_command.clone(),
                    submitted_command,
                    None,
                    None,
                    None,
                    None,
                ))
            }

            AncoSessionRequest::Save => {
                self.composing_text.stop_composition();
                self.converter.stop_composition();
                let saved = self.converter.commit_update_learning_data();
                let message = if let Err(error) = saved {
                    swift_utils::debug!("LearningManager save failed", error);
                    "failed to save"
                } else if self
                    .request_options_state
                    .learning_type
                    .need_update_memory()
                {
                    "saved"
                } else {
                    "anything should not be saved because the learning type is not for update memory"
                };
                Ok(self.make_result(
                    Action::Saved,
                    submitted_command.clone(),
                    submitted_command,
                    Some(message.to_owned()),
                    None,
                    None,
                    None,
                ))
            }

            AncoSessionRequest::PredictInput {
                count: requested_count,
                max_entropy,
                min_length,
            } => {
                let predict_count = 1.max(requested_count.min(50));
                let predict_min_length = 1.max(min_length.min(predict_count));
                let ip_start = Instant::now();
                let options = self.request_options(Some(&self.left_side_context.clone()));
                let (predicted_text, suffix_count) = self.converter.predict_next_input_text(
                    &self.left_side_context.clone(),
                    &self.composing_text,
                    predict_count,
                    predict_min_length,
                    max_entropy,
                    &options,
                    &self.input_style.clone(),
                    self.debug_possible_nexts,
                );
                let predictive_input_time = ip_start.elapsed().as_secs_f64();
                if predicted_text.is_empty() {
                    return Ok(self.make_result(
                        Action::NoAction,
                        submitted_command.clone(),
                        submitted_command,
                        None,
                        None,
                        Some(predictive_input_time),
                        None,
                    ));
                }

                if suffix_count > 0 {
                    self.composing_text
                        .delete_backward_from_cursor_position(suffix_count);
                }

                let insert_text = if self.input_style == InputStyle::Roman2Kana {
                    predicted_text.to_hiragana()
                } else {
                    predicted_text
                };
                self.composing_text
                    .insert_str_at_cursor_position(&insert_text, &self.input_style);
                let executed_command = AncoSessionRequest::Input(insert_text);

                Ok(self.update_candidates(
                    submitted_command,
                    executed_command,
                    None,
                    Some(predictive_input_time),
                ))
            }

            AncoSessionRequest::Help => Ok(self.make_result(
                Action::HelpRequested,
                submitted_command.clone(),
                submitted_command,
                Some(AncoSessionRequest::help_text()),
                None,
                None,
                None,
            )),

            AncoSessionRequest::TypoCorrection(_) => Ok(self.make_result(
                Action::NoAction,
                submitted_command.clone(),
                submitted_command,
                None,
                None,
                None,
                None,
            )),

            AncoSessionRequest::MoveCursor(count) => {
                if !self.move_cursor_across_context_boundary(count) {
                    return Ok(self.make_result(
                        Action::NoAction,
                        submitted_command.clone(),
                        submitted_command,
                        None,
                        None,
                        None,
                        None,
                    ));
                }
                self.did_experience_segment_edition = !self.composing_text.is_at_end_index();
                Ok(
                    self.update_candidates(
                        submitted_command.clone(),
                        submitted_command,
                        None,
                        None,
                    ),
                )
            }

            AncoSessionRequest::EditSegment(count) => {
                if self.composing_text.is_empty() {
                    return Ok(self.make_result(
                        Action::NoAction,
                        submitted_command.clone(),
                        submitted_command,
                        None,
                        None,
                        None,
                        None,
                    ));
                }
                self.edit_segment(count);
                Ok(
                    self.update_candidates(
                        submitted_command.clone(),
                        submitted_command,
                        None,
                        None,
                    ),
                )
            }

            AncoSessionRequest::SetConfig { key, value } => {
                self.update_config(&key, &value)?;
                self.page = 0;
                if same_string(&key, "view") {
                    self.last_candidates = self.current_candidates();
                }
                Ok(self.make_result(
                    Action::ConfigUpdated,
                    submitted_command.clone(),
                    submitted_command,
                    Some(format!("{key}={value}")),
                    None,
                    None,
                    None,
                ))
            }

            AncoSessionRequest::SetContext(context) => {
                self.left_side_context.push_str(&context);
                Ok(self.make_result(
                    Action::NoAction,
                    submitted_command.clone(),
                    submitted_command,
                    None,
                    None,
                    None,
                    None,
                ))
            }

            AncoSessionRequest::SpecialInput(special_input) => {
                match special_input {
                    SpecialInput::EndOfText => {
                        self.composing_text
                            .insert_at_cursor_position(vec![InputElement::new(
                                InputPiece::CompositionSeparator,
                                self.input_style.clone(),
                            )]);
                    }
                }
                Ok(
                    self.update_candidates(
                        submitted_command.clone(),
                        submitted_command,
                        None,
                        None,
                    ),
                )
            }

            AncoSessionRequest::DumpHistory(file_path) => {
                let file_name = file_path.unwrap_or_else(|| "history.txt".to_owned());
                let mut commands = self.initial_config_commands();
                commands.extend(self.replayable_histories());
                let content = commands
                    .iter()
                    .map(AncoSessionRequest::encoded_command)
                    .collect::<Vec<_>>()
                    .join("\n");
                let url = PathBuf::from(file_name);
                crate::file_system::write_atomically(&url, content.as_bytes())
                    .map_err(|error| SessionError::HistoryDumpFailed(url.clone(), error))?;
                Ok(self.make_result(
                    Action::NoAction,
                    submitted_command.clone(),
                    submitted_command,
                    None,
                    None,
                    None,
                    None,
                ))
            }

            AncoSessionRequest::SelectCandidate(index) => {
                let Some(candidate) = usize::try_from(index)
                    .ok()
                    .and_then(|i| self.last_candidates.get(i))
                    .cloned()
                else {
                    return Err(SessionError::InvalidCandidateIndex(index));
                };
                self.converter.set_completed_data(candidate.clone());
                self.converter.update_learning_data(&candidate);
                self.composing_text
                    .prefix_complete(&candidate.composing_count);
                if self.composing_text.is_empty() {
                    self.composing_text.stop_composition();
                    self.converter.stop_composition();
                } else {
                    let count = to_isize(characters(self.composing_text.convert_target()).len())
                        - self.composing_text.convert_target_cursor_position();
                    let _ = self.composing_text.move_cursor_from_cursor_position(count);
                }
                self.did_experience_segment_edition = false;
                self.left_side_context.push_str(&candidate.text);
                Ok(self.update_candidates(
                    submitted_command.clone(),
                    submitted_command,
                    Some(format!("Submit {}", candidate.text)),
                    None,
                ))
            }

            AncoSessionRequest::Input(raw_input) => {
                let input = Self::normalize(&raw_input);
                self.composing_text
                    .insert_str_at_cursor_position(&input, &self.input_style);
                Ok(self.update_candidates(
                    submitted_command,
                    AncoSessionRequest::Input(input),
                    None,
                    None,
                ))
            }
        }
    }

    /// `reset()`
    pub fn reset(&mut self) {
        self.composing_text.stop_composition();
        self.converter.stop_composition();
        self.last_candidates = Vec::new();
        self.last_main_candidates = Vec::new();
        self.last_prediction_candidates = Vec::new();
        self.left_side_context = String::new();
        self.right_side_context = String::new();
        self.page = 0;
        self.did_experience_segment_edition = false;
    }

    /// `experimentalRequestTypoCorrection(config:)`
    pub fn experimental_request_typo_correction(
        &mut self,
        config: &ExperimentalTypoCorrectionConfig,
    ) -> TypoCorrectionResult {
        let start = Instant::now();
        let left_side_context = self.left_side_context.clone();
        let options = self.request_options(Some(&left_side_context));
        let candidates = self.converter.experimental_request_typo_correction(
            &left_side_context,
            &self.composing_text,
            &options,
            &self.input_style,
            config,
        );
        TypoCorrectionResult {
            candidates,
            elapsed_time: start.elapsed().as_secs_f64(),
        }
    }

    fn update_candidates(
        &mut self,
        submitted_command: AncoSessionRequest,
        executed_command: AncoSessionRequest,
        message: Option<String>,
        predictive_input_time: Option<f64>,
    ) -> ExecutionResult {
        let start = Instant::now();
        let options = self.request_options(Some(&self.left_side_context.clone()));
        let result = self
            .converter
            .request_candidates(&self.composing_text.prefix_to_cursor_position(), &options);
        let whole_match = self.request_options_state.request_query == RequestQuery::PerfectMatch;
        let main_results: Vec<Candidate> = result
            .main_results
            .into_iter()
            .filter(|candidate| {
                if !whole_match {
                    return true;
                }
                let AncoSessionRequest::Input(input) = &executed_command else {
                    return false;
                };
                let ruby: String = candidate.data.iter().map(|d| d.ruby.as_str()).collect();
                same_string(&ruby, &input.to_katakana())
            })
            .collect();
        self.last_main_candidates = main_results.clone();
        self.last_prediction_candidates = result.prediction_results;
        self.last_candidates = self.current_candidates();
        self.page = 0;

        let entropy = if whole_match {
            Self::calculate_entropy(&main_results)
        } else {
            None
        };
        self.make_result(
            Action::CandidatesUpdated,
            submitted_command,
            executed_command,
            message,
            Some(start.elapsed().as_secs_f64()),
            predictive_input_time,
            entropy,
        )
    }

    #[expect(clippy::too_many_arguments, reason = "Swift の makeResult と同じ引数")]
    fn make_result(
        &self,
        action: Action,
        submitted_command: AncoSessionRequest,
        executed_command: AncoSessionRequest,
        message: Option<String>,
        elapsed_time: Option<f64>,
        predictive_input_time: Option<f64>,
        entropy: Option<f64>,
    ) -> ExecutionResult {
        let start_index = self.page * self.display_top_n;
        let end_index =
            (start_index + self.display_top_n).min(to_isize(self.last_candidates.len()));
        let displayed_candidates = if start_index < end_index {
            // INFALLIBLE: 元は `lastCandidates[startIndex..<endIndex]`。範囲外なら Swift も停止する。
            super::super::util::slice_or_trap(
                &self.last_candidates,
                super::super::util::to_index(start_index),
                super::super::util::to_index(end_index),
            )
            .to_vec()
        } else {
            Vec::new()
        };
        ExecutionResult {
            action,
            submitted_command,
            executed_command,
            composing_text: self.composing_text.clone(),
            left_side_context: self.left_side_context.clone(),
            right_side_context: self.right_side_context.clone(),
            candidates: self.last_candidates.clone(),
            displayed_candidates,
            displayed_candidate_start_index: start_index,
            page: self.page,
            histories: self.histories.clone(),
            message,
            elapsed_time,
            predictive_input_time,
            entropy,
        }
    }

    fn current_candidates(&self) -> Vec<Candidate> {
        match self.view {
            CandidateView::Main => self.last_main_candidates.clone(),
            CandidateView::Prediction => self.last_prediction_candidates.clone(),
        }
    }

    fn edit_segment(&mut self, count: isize) {
        if count > 0 {
            if self.composing_text.is_at_end_index() && !self.did_experience_segment_edition {
                let _ = self.composing_text.move_cursor_from_cursor_position(
                    -self.composing_text.convert_target_cursor_position() + count,
                );
            } else {
                let _ = self.composing_text.move_cursor_from_cursor_position(count);
            }
        } else {
            let _ = self.composing_text.move_cursor_from_cursor_position(count);
        }
        if self.composing_text.is_at_start_index() {
            let _ = self.composing_text.move_cursor_from_cursor_position(1);
        }
        self.did_experience_segment_edition = true;
    }

    fn move_cursor_across_context_boundary(&mut self, count: isize) -> bool {
        if self.composing_text.is_empty() {
            if count < 0 {
                let left_count = to_isize(characters(&self.left_side_context).len());
                let moved_count = (-count).min(left_count);
                if moved_count <= 0 {
                    return false;
                }
                let moved_count = super::super::util::to_index(moved_count);
                let moved_context = suffix_string(&self.left_side_context, moved_count);
                self.left_side_context = drop_last(&self.left_side_context, moved_count);
                self.right_side_context = format!("{moved_context}{}", self.right_side_context);
                return true;
            } else if count > 0 {
                let right_count = to_isize(characters(&self.right_side_context).len());
                let moved_count = count.min(right_count);
                if moved_count <= 0 {
                    return false;
                }
                let moved_count = super::super::util::to_index(moved_count);
                let moved_context =
                    super::super::util::prefix_string(&self.right_side_context, moved_count);
                self.right_side_context = drop_first(&self.right_side_context, moved_count);
                self.left_side_context.push_str(&moved_context);
                return true;
            }
            return false;
        }

        if count >= 0 {
            let _ = self.composing_text.move_cursor_from_cursor_position(count);
            return true;
        }

        let next_cursor_position = self.composing_text.convert_target_cursor_position() + count;
        if next_cursor_position >= 0 {
            let _ = self.composing_text.move_cursor_from_cursor_position(count);
            return true;
        }

        let left_count = to_isize(characters(&self.left_side_context).len());
        let moved_count = (-next_cursor_position).min(left_count);
        if moved_count <= 0 {
            return false;
        }
        let moved_count = super::super::util::to_index(moved_count);

        let moved_context = suffix_string(&self.left_side_context, moved_count);
        self.left_side_context = drop_last(&self.left_side_context, moved_count);
        let mut input: Vec<InputElement> = characters(&moved_context)
            .into_iter()
            .map(|character| InputElement::from_character(character, InputStyle::Direct))
            .collect();
        input.extend(self.composing_text.input().iter().cloned());
        self.composing_text = ComposingText::new(
            0,
            input,
            format!("{moved_context}{}", self.composing_text.convert_target()),
        );
        true
    }

    fn request_options(&self, left_side_context: Option<&str>) -> ConvertRequestOptions {
        let mut options = self.request_options_state.clone();
        match &options.zenzai_mode.version_dependent_mode {
            ZenzaiVersionDependentMode::V2(mode) => {
                options.zenzai_mode.version_dependent_mode =
                    ZenzaiVersionDependentMode::V2(ZenzaiV2DependentMode {
                        profile: mode.profile.clone(),
                        left_side_context: left_side_context.map(str::to_owned),
                        max_left_side_context_length: mode.max_left_side_context_length,
                    });
            }
            ZenzaiVersionDependentMode::V3(mode) => {
                options.zenzai_mode.version_dependent_mode =
                    ZenzaiVersionDependentMode::V3(ZenzaiV3DependentMode {
                        profile: mode.profile.clone(),
                        topic: mode.topic.clone(),
                        style: mode.style.clone(),
                        preference: mode.preference.clone(),
                        left_side_context: left_side_context.map(str::to_owned),
                        right_side_context: Some(self.right_side_context.clone()),
                        max_left_side_context_length: mode.max_left_side_context_length,
                        max_right_side_context_length: mode.max_right_side_context_length,
                        enable_alignment_separator: mode.enable_alignment_separator,
                    });
            }
        }
        options
    }

    fn update_config(&mut self, key: &str, value: &str) -> Result<(), SessionError> {
        let invalid = || SessionError::InvalidConfigValue {
            key: key.to_owned(),
            value: value.to_owned(),
        };
        let empty_to_none = |value: &str| {
            if value.is_empty() {
                None
            } else {
                Some(value.to_owned())
            }
        };
        let mode = &mut self.request_options_state.zenzai_mode;
        match key {
            "displayTopN" => {
                let parsed = value
                    .parse::<isize>()
                    .ok()
                    .filter(|parsed| *parsed > 0)
                    .ok_or_else(invalid)?;
                self.display_top_n = parsed;
            }
            "view" => {
                self.view = CandidateView::from_raw_value(value).ok_or_else(invalid)?;
            }
            "inputStyle" => match value {
                "direct" => self.input_style = InputStyle::Direct,
                "roman2kana" => self.input_style = InputStyle::Roman2Kana,
                _ => return Err(invalid()),
            },
            "onlyWholeConversion" => {
                let parsed = Self::parse_bool(value).ok_or_else(invalid)?;
                self.request_options_state.request_query = if parsed {
                    RequestQuery::PerfectMatch
                } else {
                    RequestQuery::Default
                };
            }
            "predictionMode" => {
                let parsed = Self::parse_prediction_mode(value).ok_or_else(invalid)?;
                self.request_options_state.require_japanese_prediction = parsed;
            }
            "zenzai.profile" => match &mut mode.version_dependent_mode {
                ZenzaiVersionDependentMode::V2(v2) => v2.profile = empty_to_none(value),
                ZenzaiVersionDependentMode::V3(v3) => v3.profile = empty_to_none(value),
            },
            "zenzai.topic" => match &mut mode.version_dependent_mode {
                ZenzaiVersionDependentMode::V2(_) => return Err(invalid()),
                ZenzaiVersionDependentMode::V3(v3) => v3.topic = empty_to_none(value),
            },
            "zenzai.rightContext" => match &mut mode.version_dependent_mode {
                ZenzaiVersionDependentMode::V2(_) => return Err(invalid()),
                ZenzaiVersionDependentMode::V3(v3) => {
                    self.right_side_context = value.to_owned();
                    v3.right_side_context = empty_to_none(value);
                }
            },
            "zenzai.alignmentSeparator" => {
                let parsed = Self::parse_bool(value).ok_or_else(invalid)?;
                match &mut mode.version_dependent_mode {
                    ZenzaiVersionDependentMode::V2(_) => return Err(invalid()),
                    ZenzaiVersionDependentMode::V3(v3) => v3.enable_alignment_separator = parsed,
                }
            }
            "zenzai.inferenceLimit" => {
                let parsed = value
                    .parse::<isize>()
                    .ok()
                    .filter(|parsed| *parsed > 0)
                    .ok_or_else(invalid)?;
                mode.inference_limit = parsed;
            }
            "zenzai.requestRichCandidates" => {
                let parsed = Self::parse_bool(value).ok_or_else(invalid)?;
                mode.request_rich_candidates = parsed;
            }
            "zenzai.experimentalPredictiveInput" => {
                let parsed = Self::parse_bool(value).ok_or_else(invalid)?;
                self.request_options_state
                    .experimental_zenzai_predictive_input = parsed;
            }
            _ => return Err(SessionError::InvalidConfigKey(key.to_owned())),
        }
        Ok(())
    }

    fn replayable_histories(&self) -> Vec<AncoSessionRequest> {
        self.histories
            .iter()
            .filter(|command| !matches!(command, AncoSessionRequest::DumpHistory(_)))
            .cloned()
            .collect()
    }

    fn initial_config_commands(&self) -> Vec<AncoSessionRequest> {
        Self::config_commands(
            &self.initial_request_options_state,
            &self.initial_input_style,
            self.initial_display_top_n,
            self.initial_view,
        )
    }

    fn config_commands(
        request_options: &ConvertRequestOptions,
        input_style: &InputStyle,
        display_top_n: isize,
        view: CandidateView,
    ) -> Vec<AncoSessionRequest> {
        let input_style_value = match input_style {
            InputStyle::Roman2Kana => "roman2kana",
            _ => "direct",
        };
        let set = |key: &str, value: String| AncoSessionRequest::SetConfig {
            key: key.to_owned(),
            value,
        };
        let bool_text = |value: bool| if value { "true" } else { "false" }.to_owned();

        let mut commands = vec![
            set("displayTopN", display_top_n.to_string()),
            set("view", view.raw_value().to_owned()),
            set("inputStyle", input_style_value.to_owned()),
            set(
                "onlyWholeConversion",
                bool_text(request_options.request_query == RequestQuery::PerfectMatch),
            ),
            set(
                "predictionMode",
                Self::prediction_mode_value(request_options.require_japanese_prediction).to_owned(),
            ),
            set(
                "zenzai.inferenceLimit",
                request_options.zenzai_mode.inference_limit.to_string(),
            ),
            set(
                "zenzai.requestRichCandidates",
                bool_text(request_options.zenzai_mode.request_rich_candidates),
            ),
            set(
                "zenzai.experimentalPredictiveInput",
                bool_text(request_options.experimental_zenzai_predictive_input),
            ),
        ];

        match &request_options.zenzai_mode.version_dependent_mode {
            ZenzaiVersionDependentMode::V2(mode) => {
                commands.push(set(
                    "zenzai.profile",
                    mode.profile.clone().unwrap_or_default(),
                ));
            }
            ZenzaiVersionDependentMode::V3(mode) => {
                commands.push(set(
                    "zenzai.profile",
                    mode.profile.clone().unwrap_or_default(),
                ));
                commands.push(set("zenzai.topic", mode.topic.clone().unwrap_or_default()));
                commands.push(set(
                    "zenzai.rightContext",
                    mode.right_side_context.clone().unwrap_or_default(),
                ));
                commands.push(set(
                    "zenzai.alignmentSeparator",
                    bool_text(mode.enable_alignment_separator),
                ));
            }
        }
        commands
    }

    fn parse_bool(value: &str) -> Option<bool> {
        match swift_lowercased(value).as_str() {
            "true" | "1" | "yes" | "on" => Some(true),
            "false" | "0" | "no" | "off" => Some(false),
            _ => None,
        }
    }

    fn parse_prediction_mode(value: &str) -> Option<PredictionMode> {
        match swift_lowercased(value).as_str() {
            "automix" => Some(PredictionMode::AutoMix),
            "manualmix" => Some(PredictionMode::ManualMix),
            "disabled" => Some(PredictionMode::Disabled),
            _ => None,
        }
    }

    const fn prediction_mode_value(mode: PredictionMode) -> &'static str {
        match mode {
            PredictionMode::AutoMix => "automix",
            PredictionMode::ManualMix => "manualmix",
            PredictionMode::Disabled => "disabled",
        }
    }

    fn normalize(input: &str) -> String {
        characters(input)
            .iter()
            .map(|character: &Character| match character.as_str() {
                "-" => "ー",
                "." => "。",
                "," => "、",
                other => other,
            })
            .collect()
    }

    fn calculate_entropy(candidates: &[Candidate]) -> Option<f64> {
        if candidates.is_empty() {
            return None;
        }
        let mut sum = 0.0_f64;
        for candidate in candidates {
            sum += f64::from(candidate.value);
        }
        let mean = sum / candidates.len() as f64;
        let exp_values: Vec<f64> = candidates
            .iter()
            .map(|candidate| (f64::from(candidate.value) - mean).exp())
            .collect();
        let mut sum_of_exp_values = 0.0_f64;
        for value in &exp_values {
            sum_of_exp_values += value;
        }
        if sum_of_exp_values <= 0.0 {
            return None;
        }
        let probabilities: Vec<f64> = exp_values
            .iter()
            .map(|value| value / sum_of_exp_values)
            .collect();
        let mut result = 0.0_f64;
        for probability in probabilities {
            result += probability * probability.ln();
        }
        Some(-result)
    }
}
