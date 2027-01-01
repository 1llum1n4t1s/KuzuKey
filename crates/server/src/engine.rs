//! 変換エンジンと、入力中の状態。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kana_kanji_converter::converter_api::convert_request_options::{Metadata, ZenzaiMode};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::{
    Candidate, ConversionSessionID, ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage,
    PredictionMode, TypoCorrectionMode,
};
#[cfg(feature = "zenzai")]
use kana_kanji_converter::converter_api::{ZenzaiV3DependentMode, ZenzaiVersionDependentMode};
use kana_kanji_converter::dictionary_management::learning_memory::{
    LearningConfig, LearningMemoryError,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::composing_text::{ComposingCount, ComposingText};
use kana_kanji_converter::input_management::input_piece::InputPiece;
use kana_kanji_converter::input_management::{InputElement, InputStyle};
use kana_kanji_converter_default_dictionary::{
    converter_with_dictionary_directory, text_replacer_with_emoji_dictionary_file,
};
use shared::proto;
use shared::proto::edit_clauses_request::Action;
use swift_utils::string_utils::StringUtils;
use swift_utils::{character_count, characters, Character};

use crate::candidate::{
    candidate_reading, construct_candidate_string, fitting_count, shrink_count, with_capitalized,
    with_english_after_katakana, Completions, RegisteredEnglish,
};
use crate::choices::Choices;
use crate::clauses::{
    divide, joined, learned, reads_as, split_clauses, Choice, ClauseConversion, Unit,
};
use crate::corrections::{self, Corrections, Kind, Record};
use crate::dates;
use crate::digits::{self, Widths};
use crate::history::{History, Pending};
use crate::proofread;
use crate::selections::Selections;
use crate::settings::ZenzaiSettings;
use crate::typo;
use crate::user_dictionary_cache::PrepareError;
use kana_kanji_converter::dictionary_management::entry::{
    DicdataElement, DicdataElementMetadata, MIDData,
};

mod alternatives;
mod chosen;
mod clause_edit;
mod correction;
mod correction_records;
mod dictionary_spelling;
mod kinds;
mod learning;
mod left;
mod letter_widths;
mod predictions;
mod proofreading;
mod reconversion;
mod volitional;

use chosen::mark_chosen;
use correction::Correction;
use kinds::{has_kana, is_kana, is_kanji, romaji};

/// server が起動時に読むファイルの場所。
#[derive(Clone, Debug)]
pub struct EnginePaths {
    pub dictionary_directory: PathBuf,
    pub emoji_dictionary_file: PathBuf,
    /// 文を変換するモデル（docs/agents/mitsume-model.md）。取得が終わるまでは無い
    pub model_directory: PathBuf,
    pub settings_file: Option<PathBuf>,
    /// 入力の履歴。None ならファイルに残さない
    pub history_file: Option<PathBuf>,
}

impl EnginePaths {
    /// 配布物の配置（実行ファイルと同じフォルダーに辞書がある）。
    pub fn in_directory(directory: &Path, settings_file: Option<PathBuf>) -> Self {
        Self {
            dictionary_directory: shared::bundled_dir(directory, "Dictionary"),
            emoji_dictionary_file: shared::bundled_dir(directory, "EmojiDictionary")
                .join("emoji_all_E15.1.txt"),
            model_directory: crate::neural_model::directory().unwrap_or_default(),
            settings_file,
            history_file: None,
        }
    }
}

/// 左の文章の前に置く、変換プロファイルの長さの上限。モデルが見る左の文章は 120 字まで。
#[cfg(feature = "zenzai")]
const MAX_PROFILE_CHARS: usize = 60;
#[cfg(feature = "zenzai")]
const MAX_CONTEXT_CHARS: usize = 120;

/// 変換プロファイルを、入力欄の文章の前に書いた文章にする。
#[cfg(feature = "zenzai")]
fn with_profile(profile: &str, context: &str) -> String {
    let profile: String = profile.trim().chars().take(MAX_PROFILE_CHARS).collect();
    if profile.is_empty() {
        return context.to_string();
    }
    let room = MAX_CONTEXT_CHARS - 1 - profile.chars().count();
    let skipped = context.chars().count().saturating_sub(room);
    let context: String = context.chars().skip(skipped).collect();
    format!("{profile}\n{context}")
}

/// 打鍵ごとの変換で `ZenzaiMode` に渡す推論回数。1 なら、大きいモデルを使う条件を厳しくして、速さを優先する。
const KEYSTROKE_INFERENCE_LIMIT: isize = 1;

/// 再変換と、Space 変換で読み全体を引き直すときの推論回数。利用者が明示的に求める変換なので時間をかけ、
/// 2 以上なら、迷うときに大きいモデルでじっくり変換し直す（docs/design/neural-conversion.md）。
const WHOLE_INFERENCE_LIMIT: isize = 4;

pub struct Engine {
    converter: KanaKanjiConverter,
    composing_text: ComposingText,
    context: String,
    right_context: String,
    /// 入力中の読みのすぐ左に確定した単語（新しいものほど後ろ）。左の文章と合わなくなったら捨てる
    left: Vec<DicdataElement>,
    /// 入力のすぐ左にある文章の終わり（`word_before`）。改行も残し、この server で確定した分も続ける
    left_end: String,
    settings: ZenzaiSettings,
    /// 最後に設定ファイルを読もうとして、読めなかった（無い場合は含めない）
    settings_unread: bool,
    /// 起動してから設定を一度でも読めた。読めていない間は、学習をオフにした利用者かもしれないので覚えない
    settings_loaded: bool,
    /// ユーザー辞書の読み直しに失敗して、やり直しを待っているもの
    waiting: Option<Waiting>,
    text_replacer: TextReplacer,
    paths: EnginePaths,
    /// 直前に返した候補の (表示した文字列, `corresponding_count`, 候補)。確定した候補の学習と `ShrinkText` に使う
    last_candidates: Vec<(String, i32, Candidate)>,
    /// 直前に調べた打鍵と、その打ち間違いの補正
    correction: Option<(String, Option<Correction>)>,
    /// 補正した候補を先頭に出しているときの、直した読み
    corrected_reading: Option<String>,
    /// 全部かなになる打ち間違いで採った直し方。前の打鍵が変わらない間は、後の打鍵にも当てる
    typo_edit: Option<typo::Edit>,
    /// 直し方を探して、採れる直し方がなかった範囲の読み（同じ範囲を打つたびに探し直さない）
    typo_searched: Vec<String>,
    /// 打ち間違いの補正で、読み全体を点数だけで変換した結果（読みごと）。辞書・学習・設定が変わるまで同じ
    scored_readings: HashMap<String, Option<Candidate>>,
    /// 打ち間違いの補正の点数の設定
    typo_tuning: typo::Tuning,
    /// 直前の補正の探索の記録（計測用）
    typo_trace: typo::Trace,
    /// 文を変換するモデルがそろっている
    model_ready: bool,
    /// 次の変換で `ZenzaiMode` に渡す推論回数
    zenzai_inference_limit: isize,
    /// 直前に辞書だけで変換した先頭。打ちかけのローマ字が残る打鍵で使う（`dictionary_spelling.rs`）
    dictionary_top: Option<Candidate>,
    /// 先頭の候補を並べ直した（`dictionary_spelling.rs`・`volitional.rs`）
    reordered: bool,
    /// ほかの区切り方の候補を求める変換のセッション
    alternatives_session: Option<ConversionSessionID>,
    /// 文節変換の状態。入力が変わったら捨てる
    clauses: Option<ClauseConversion>,
    /// まだファイルに書いていない学習があるか
    learning_unsaved: bool,
    /// 学習の保存を予約したか
    save_requested: bool,
    /// 覚える回数に届くまでの、確定の回数
    selections: Selections,
    /// 先頭の候補から選び直した 1 文節の表記（`chosen.rs`）
    choices: Choices,
    /// 選び直した表記を先頭に出す前の、先頭の候補
    converted_first: Option<String>,
    /// エンジンに渡すユーザー辞書の LOUDS のフォルダー。LOUDS にできないときは `./test`（何も無い場所）
    user_dictionary_url: PathBuf,
    /// ユーザー辞書の英単語。先頭を大文字にした候補を足さない
    registered_english: RegisteredEnglish,
    /// client が予測の付いた一覧に対応している
    client_predictions: bool,
    /// パスワードの欄など、入力を覚えない欄
    private_input: bool,
    /// この入力の間に記憶を消した候補（数字は半角）。同じ入力で確定しても、覚え直さない
    forgotten: Vec<String>,
    /// いま確定しているのは、この入力の間に記憶を消した候補か
    commits_forgotten: bool,
    /// 上の 2 つを受け取った後、入力の始まりの `ClearText` がまだ来ていない
    client_fresh: bool,
    /// 直前の一覧の先頭に出した予測
    predictions: Vec<predictions::Prediction>,
    history: History,
    corrections: Corrections,
    /// 確定の途中の入力
    unit: Pending,
}

/// ユーザー辞書の LOUDS が無いときにエンジンへ渡す場所（何も置かれていない相対パス）
const NO_USER_DICTIONARY: &str = "./test";

/// LOUDS にしたユーザー辞書を置くフォルダーの名前（設定のフォルダーの下）
const USER_DICTIONARY_CACHE: &str = "user_dictionary_cache";

/// ユーザー辞書の読み直しの失敗（読めないファイルがある・書き出せない）の後に、やり直しを待っているもの。
struct Waiting {
    /// 全部が読めるようになるまで試さないファイル
    paths: Vec<PathBuf>,
    next: Instant,
    /// 続けて失敗した回数
    failures: u32,
}

/// 自動のやり直しが失敗した後の、最初の間隔と上限
const FIRST_RETRY_DELAY: Duration = Duration::from_secs(60);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(30 * 60);

/// 学習に使う最大の記憶数
const MAX_MEMORY_COUNT: i64 = 65536;

/// 文節の候補を求めるときの `n_best`
const CLAUSE_CANDIDATE_COUNT: usize = 20;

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
            shared::log_error!(
                "emoji dictionary not found: {}",
                paths.emoji_dictionary_file.display()
            );
        }
        if !cfg!(feature = "zenzai") {
            println!("This build does not include the sentence model");
        }

        let mut engine = Self {
            converter: converter_with_dictionary_directory(&paths.dictionary_directory, true),
            composing_text: ComposingText::default(),
            context: String::new(),
            right_context: String::new(),
            left: Vec::new(),
            left_end: String::new(),
            settings: ZenzaiSettings::default(),
            settings_unread: false,
            settings_loaded: false,
            waiting: None,
            text_replacer: text_replacer_with_emoji_dictionary_file(
                paths.emoji_dictionary_file.clone(),
            ),
            paths,
            last_candidates: Vec::new(),
            correction: None,
            corrected_reading: None,
            typo_edit: None,
            typo_searched: Vec::new(),
            scored_readings: HashMap::new(),
            typo_tuning: typo::Tuning::default(),
            typo_trace: typo::Trace::default(),
            model_ready: false,
            zenzai_inference_limit: KEYSTROKE_INFERENCE_LIMIT,
            dictionary_top: None,
            reordered: false,
            alternatives_session: None,
            clauses: None,
            learning_unsaved: false,
            save_requested: false,
            selections: Selections::default(),
            choices: Choices::default(),
            converted_first: None,
            user_dictionary_url: PathBuf::from(NO_USER_DICTIONARY),
            registered_english: RegisteredEnglish::new(),
            client_predictions: false,
            private_input: false,
            forgotten: Vec::new(),
            commits_forgotten: false,
            client_fresh: false,
            predictions: Vec::new(),
            history: History::default(),
            corrections: Corrections::default(),
            unit: Pending::default(),
        };
        engine.history = History::new(engine.paths.history_file.clone());
        engine.corrections = Corrections::new(
            engine
                .paths
                .history_file
                .as_deref()
                .map(|file| file.with_file_name(corrections::FILENAME)),
        );
        engine.selections = Selections::new(engine.learning_directory().as_deref());
        engine.choices = Choices::new(engine.learning_directory().as_deref());
        if let Some(directory) = engine.learning_directory() {
            if let Err(error) = std::fs::create_dir_all(&directory) {
                shared::log_error!("Failed to create the learning directory: {error}");
            }
        }
        let warmed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            engine.load_config();
            engine.append_text("a");
            engine.clear_text();
        }));
        if warmed.is_err() {
            shared::log_error!("The warm-up conversion panicked; continuing without it");
            engine.reset_after_panic();
        }

        Ok(engine)
    }

    pub fn append_text(&mut self, text: &str) -> proto::ComposingText {
        self.drop_clauses();
        // まとめて送られた分も、1 字ずつ打ったのと同じ結果にする
        for char in text.chars() {
            self.insert_typed(char.encode_utf8(&mut [0; 4]));
        }
        let response = self.convert();
        self.with_predictions(response)
    }

    /// client が予測に対応しているかと、入力を覚えない欄かを受け取る。
    pub fn set_client(&mut self, predictions: bool, private_input: bool) {
        self.client_predictions = predictions;
        self.private_input = private_input;
        self.client_fresh = true;
    }

    /// 入力した内容を覚えるか。
    fn records_learning(&self) -> bool {
        self.learning_enabled() && !self.private_input && !self.commits_forgotten
    }

    /// 確定した分を、途中の入力に足す。覚えない欄の分が混ざる入力は、後で欄が変わっても覚えない。
    fn push_unit(&mut self, reading: &str, text: &str) {
        self.unit.push(reading, text);
        if !self.records_learning() {
            self.unit.invalidate();
        }
    }

    /// 途中の入力を、1 件の履歴にする。
    fn record_unit(&mut self) {
        if let Some((reading, text)) = self.unit.take() {
            if self.records_learning() && !self.was_forgotten(&text) {
                self.history.record(reading, text);
            }
        }
    }

    /// 打った文字をカーソルの位置に入れる。
    fn insert_typed(&mut self, text: &str) {
        if let Some(digit) = digits::wide_element(text) {
            self.composing_text.insert_at_cursor_position(vec![digit]);
            return;
        }
        let style = self.style_for(text);
        self.composing_text
            .insert_str_at_cursor_position(text, &style);
    }

    /// 打った文字の入力方式。ローマ字立ち直り（`input.roman_recovery`）では、続けて打った「w」を
    /// 「っ」にせず、そのまま入れる。
    fn style_for(&mut self, text: &str) -> InputStyle {
        if !self.settings.roman_recovery {
            return InputStyle::Roman2Kana;
        }
        let before = self.composing_text.convert_target_before_cursor();
        if text == "w" && before.ends_with('w') {
            return InputStyle::Direct;
        }
        if matches!(text, "a" | "i" | "u" | "e" | "o")
            && before.ends_with("ww")
            && !before.ends_with("www")
        {
            self.composing_text.delete_backward_from_cursor_position(2);
            self.composing_text
                .insert_str_at_cursor_position("ww", &InputStyle::Roman2Kana);
        }
        InputStyle::Roman2Kana
    }

    pub fn remove_text(&mut self) -> proto::ComposingText {
        self.drop_clauses();
        self.composing_text.delete_backward_from_cursor_position(1);
        let response = self.convert();
        self.with_predictions(response)
    }

    pub fn move_cursor(&mut self, offset: i32) -> proto::ComposingText {
        self.drop_clauses();
        self.composing_text
            .move_cursor_from_cursor_position(offset as isize);
        let response = self.convert();
        self.with_predictions(response)
    }

    pub fn clear_text(&mut self) {
        self.composing_text = ComposingText::default();
        self.discard_candidates();
        self.drop_clauses();
        self.forgotten.clear();
        self.commits_forgotten = false;
    }

    /// 入力が変わったので、前の変換から得た派生状態（候補・打ち間違いの補正）を捨てる。
    fn discard_candidates(&mut self) {
        self.last_candidates.clear();
        self.predictions.clear();
        self.correction = None;
        self.corrected_reading = None;
        self.typo_edit = None;
        self.typo_searched.clear();
        self.scored_readings.clear();
    }

    /// 入力全体を確定する。確定した候補を学習してから、入力を空にする。
    /// 文節変換の結果をそのまま確定したときは、文節ごとに選んだ候補を学習する。
    pub fn commit_text(&mut self, committed_text: &str, index: i32) {
        let widths = Widths::of(self.composing_text.input(), self.settings.half_numbers);
        let reading = self.composing_text.convert_target().to_string();
        let same = self.clauses.as_ref().is_some_and(|clauses| {
            let text = clauses.text(&widths);
            text == committed_text || digits::half(&text) == digits::half(committed_text)
        });
        if !same {
            self.drop_clauses();
        }
        self.commits_forgotten = self.was_forgotten(committed_text)
            || self.clauses.as_ref().is_some_and(|clauses| {
                clauses
                    .units
                    .iter()
                    .filter_map(Unit::chosen)
                    .any(|choice| self.was_forgotten(&choice.text))
            });
        let words = match self.clauses.take() {
            Some(clauses) => {
                self.learn_clauses(&clauses);
                let words = clauses.words();
                let stray = digits::has_stray(self.word_before(), &words);
                let dated = clauses.units.iter().any(|unit| {
                    unit.chosen()
                        .is_some_and(|choice| dates::is_date(&unit.reading, &choice.text))
                }) || clauses.origin.as_ref().is_some_and(|origin| origin.dated);
                if !dated {
                    self.record_clauses(&clauses, committed_text);
                }
                if let Some(origin) = clauses.origin.as_ref().filter(|_| !dated) {
                    if clauses.units.len() == 1
                        && origin.kind == Kind::Clauses
                        && origin.reading == reading
                        && !stray
                    {
                        self.note_choice(&reading, &origin.text, committed_text, &words);
                    }
                    if let Some(first) = &origin.candidate {
                        let committed = format!("{}{committed_text}", origin.committed_text);
                        self.forget_rejected(first, &committed);
                    }
                }
                self.push_unit(&reading, committed_text);
                if !clauses.units.iter().all(Unit::is_candidate) {
                    self.unit.invalidate();
                }
                if stray {
                    self.unit.invalidate();
                }
                words
            }
            None => match self.learn(committed_text, None, index) {
                Some((None, _)) if dates::is_date(&reading, committed_text) => {
                    self.unit.invalidate();
                    Vec::new()
                }
                Some((predicted, words)) => {
                    let stray = digits::has_stray(self.word_before(), &words);
                    if !stray {
                        self.note_listed_choice(&reading, committed_text, index, &words);
                    }
                    self.record_listed(
                        &reading,
                        predicted.as_deref(),
                        committed_text,
                        index,
                        false,
                    );
                    self.forget_rejected_list(
                        &reading,
                        predicted.as_deref(),
                        committed_text,
                        index,
                    );
                    self.push_unit(predicted.as_deref().unwrap_or(&reading), committed_text);
                    if stray {
                        self.unit.invalidate();
                    }
                    words
                }
                None => {
                    if !committed_text.is_empty() {
                        self.unit.invalidate();
                    }
                    Vec::new()
                }
            },
        };
        self.record_unit();
        if !std::mem::take(&mut self.client_fresh) {
            self.client_predictions = false;
            self.private_input = false;
        }
        self.extend_left(committed_text, words);
        if committed_text.is_empty() || self.learning_enabled() {
            self.stop_composition();
        }
        self.clear_text();
    }

    /// 設定と辞書のあるフォルダー（`%APPDATA%\KuzuKey`）。設定ファイルが無いテストでは None。
    fn data_directory(&self) -> Option<&Path> {
        self.paths.settings_file.as_deref().and_then(Path::parent)
    }

    /// 先頭を確定して、残りを変換する。`committed_text` は確定する候補の文字列（学習に使う）。
    pub fn shrink_text(
        &mut self,
        offset: i32,
        committed_text: &str,
        index: i32,
    ) -> proto::ComposingText {
        self.drop_clauses();
        if committed_text.is_empty() {
            self.forget_left();
        }
        self.commits_forgotten = self.was_forgotten(committed_text);
        let learned = self.learn(committed_text, Some(offset), index);
        let (predicted, words) = match learned {
            Some((predicted, words)) => (Some(predicted), words),
            None => (None, Vec::new()),
        };
        if words.is_empty() || self.commits_forgotten {
            self.stop_composition();
        }
        let stray = digits::has_stray(self.word_before(), &words);
        self.extend_left(committed_text, words.clone());
        let count = shrink_count(
            self.last_candidates
                .iter()
                .map(|(_, wire, candidate)| (*wire, &candidate.composing_count)),
            offset,
            self.composing_text.input().len(),
        );
        let before = self.composing_text.convert_target().to_string();
        self.composing_text.prefix_complete(&count);
        let consumed = before.strip_suffix(self.composing_text.convert_target());
        let dated = !matches!(predicted, Some(Some(_))) && dates::is_date(&before, committed_text);
        if let Some(predicted) = predicted.as_ref().filter(|_| !dated) {
            let partial = !self.composing_text.convert_target().is_empty();
            if !partial && !stray {
                self.note_listed_choice(&before, committed_text, index, &words);
            }
            self.record_listed(
                &before,
                predicted.as_deref(),
                committed_text,
                index,
                partial,
            );
            if !partial
                && self.forget_rejected_list(&before, predicted.as_deref(), committed_text, index)
            {
                self.stop_composition();
            }
        }
        match predicted.and_then(|predicted| predicted.or(consumed.map(str::to_string))) {
            Some(reading) => self.push_unit(&reading, committed_text),
            None => self.unit.invalidate(),
        }
        if dated || stray {
            self.unit.invalidate();
        }
        if self.composing_text.convert_target().is_empty() {
            self.record_unit();
            self.forgotten.clear();
        }
        self.commits_forgotten = false;
        let response = self.convert();
        self.with_predictions(response)
    }

    /// カーソルより左の文章のうち最後の段落と、右の文章のうち最初の段落を文脈にする。
    pub fn set_context(&mut self, context: &str, right_context: &str) {
        self.right_context = right_context
            .split(['\r', '\n'])
            .next()
            .unwrap_or_default()
            .to_string();
        self.context = context
            .split(['\r', '\n'])
            .rfind(|s| !s.is_empty())
            .unwrap_or_default()
            .to_string();
        left::keep_matching(&mut self.left, context);
        self.left_end = left::end_of(context);
    }

    pub fn load_config(&mut self) {
        self.load_settings();
        self.reload_user_dictionary();
    }

    fn load_settings(&mut self) {
        let used_zenzai = self.uses_zenzai();
        if let Some(path) = &self.paths.settings_file {
            self.settings_unread = !self.settings.load(path);
            self.settings_loaded |= !self.settings_unread;
        }
        self.model_ready = self.paths.model_directory.is_dir();
        self.correction = None;
        self.scored_readings.clear();
        if self.uses_zenzai() != used_zenzai {
            self.context.clear();
            self.right_context.clear();
            self.left_end.clear();
        }
    }

    /// 文を変換するモデルがそろったので、使い始める。
    pub fn use_arrived_model(&mut self) {
        self.load_settings();
        self.forget_alternatives();
    }

    /// 読めなかった設定を読み直す。辞書は、`dictionary_changed` か、待っているもの（`waiting`）が
    /// 読めるようになって次に試す時刻が来たときに読み直す。
    pub fn refresh_unread(&mut self, dictionary_changed: bool) {
        self.refresh_unread_at(dictionary_changed, Instant::now());
    }

    fn refresh_unread_at(&mut self, dictionary_changed: bool, now: Instant) {
        let settings_readable = || {
            let path = self.paths.settings_file.as_deref();
            path.is_none_or(crate::user_dictionary_cache::is_readable)
        };
        if self.settings_unread && settings_readable() {
            self.load_settings();
            if !self.settings_unread {
                self.forget_alternatives();
            }
        }
        let due = self
            .waiting
            .as_ref()
            .filter(|waiting| {
                now >= waiting.next
                    && waiting
                        .paths
                        .iter()
                        .all(|path| crate::user_dictionary_cache::is_readable(path))
            })
            .map(|waiting| waiting.failures);
        if dictionary_changed {
            self.reload_user_dictionary_at(0, now);
        } else if let Some(failures) = due {
            self.reload_user_dictionary_at(failures, now);
        }
    }

    /// ユーザー辞書のファイルが変わったときに、辞書を読み直す（設定の更新と、他の PC との同期の後）。
    pub fn reload_user_dictionary(&mut self) {
        self.reload_user_dictionary_at(0, Instant::now());
    }

    /// `failures` は、この読み直しの前に続けて失敗した回数。
    fn reload_user_dictionary_at(&mut self, failures: u32, now: Instant) {
        self.scored_readings.clear();
        self.load_user_dictionary(failures, now);
        self.forget_alternatives();
    }

    /// `paths` が読めるようになったら読み直す。失敗が続くほど、次に試すまでの間隔を倍にする。
    fn wait_for(&mut self, paths: Vec<PathBuf>, failures: u32, now: Instant) {
        let delay = match failures {
            0 => Duration::ZERO,
            _ => (FIRST_RETRY_DELAY * (1 << (failures - 1).min(5))).min(MAX_RETRY_DELAY),
        };
        self.waiting = Some(Waiting {
            paths,
            next: now + delay,
            failures: failures.saturating_add(1),
        });
    }

    /// ニューラル変換を使うか。モデルの取得が終わるまでは使わない。
    pub fn uses_zenzai(&self) -> bool {
        cfg!(feature = "zenzai")
            && self.settings.enable
            && self.model_ready
            && shared::cpu_supports_zenzai()
    }

    #[cfg(test)]
    pub(crate) fn context(&self) -> &str {
        &self.context
    }

    #[cfg(test)]
    pub(crate) fn private_input(&self) -> bool {
        self.private_input
    }

    /// ユーザー辞書を読み直す。ファイルが無ければ空、壊れていれば今の辞書のまま。
    fn load_user_dictionary(&mut self, failures: u32, now: Instant) {
        let Some(path) = self
            .data_directory()
            .map(|directory| directory.join(shared::user_dictionary::FILENAME))
        else {
            return;
        };
        self.waiting = None;
        let dictionary = match std::fs::read(&path) {
            Ok(bytes) => match shared::user_dictionary::UserDictionary::parse(&bytes) {
                Some(dictionary) => dictionary,
                None => {
                    shared::log_error!("Failed to parse the user dictionary");
                    return;
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(error) => {
                shared::log_error!("Failed to read the user dictionary: {error}");
                self.wait_for(vec![path], failures, now);
                return;
            }
        };
        let (words, shortcuts) = crate::user_words::elements(&dictionary);
        self.registered_english = words
            .iter()
            .chain(&shortcuts)
            .filter(|element| element.word.starts_with(|c: char| c.is_ascii_lowercase()))
            .map(|element| (element.ruby.clone(), element.word.clone()))
            .collect();
        let cached = if self.converter.retry_unread_files() {
            let (louds_words, dynamic_words) =
                self.converter.split_user_dictionary_entries(words.clone());
            let (louds_shortcuts, dynamic_shortcuts) = self
                .converter
                .split_user_dictionary_entries(shortcuts.clone());
            self.write_user_dictionary_cache(&louds_words, &louds_shortcuts)
                .map(|directory| {
                    directory.map(|directory| (directory, dynamic_words, dynamic_shortcuts))
                })
        } else {
            Err(vec![self.char_id_file()])
        };
        match cached {
            Ok(Some((directory, dynamic_words, dynamic_shortcuts))) => {
                self.converter
                    .import_dynamic_user_dictionary(dynamic_words, dynamic_shortcuts);
                self.use_user_dictionary_url(directory);
            }
            result => {
                self.converter
                    .import_dynamic_user_dictionary(words, shortcuts);
                self.use_user_dictionary_url(PathBuf::from(NO_USER_DICTIONARY));
                if let Err(paths) = result {
                    self.wait_for(paths, failures, now);
                }
            }
        }
    }

    /// エンジンが引くユーザー辞書の場所を変え、前の場所の LOUDS とシャードを捨てさせる。
    fn use_user_dictionary_url(&mut self, url: PathBuf) {
        self.converter.update_user_dictionary_url(&url, true);
        self.user_dictionary_url = url;
    }

    fn char_id_file(&self) -> PathBuf {
        self.paths.dictionary_directory.join("louds/charID.chid")
    }

    /// LOUDS に書ける語を `user_dictionary_cache` に書き出し、そのフォルダーを返す。
    /// 古いフォルダーは消す。書ける語が無ければ `Ok(None)`。作れなかったときは何も消さず、
    /// 読めるようになるのを待つファイル（分からなければ空）を `Err` で返す。
    fn write_user_dictionary_cache(
        &self,
        words: &[DicdataElement],
        shortcuts: &[DicdataElement],
    ) -> Result<Option<PathBuf>, Vec<PathBuf>> {
        let Some(data_directory) = self.data_directory() else {
            return Ok(None);
        };
        let root = data_directory.join(USER_DICTIONARY_CACHE);
        if words.is_empty() && shortcuts.is_empty() {
            crate::user_dictionary_cache::remove_stale(&root, None);
            return Ok(None);
        }
        let char_id_file = self.char_id_file();
        let prepared = std::fs::read(&char_id_file)
            .map_err(|_| PrepareError::Unreadable(char_id_file.clone()))
            .and_then(|char_id| {
                crate::user_dictionary_cache::prepare(
                    &self.converter,
                    &root,
                    &char_id,
                    words,
                    shortcuts,
                )
            });
        match prepared {
            Ok(directory) => {
                let keep = directory.file_name().map(|name| name.to_string_lossy());
                crate::user_dictionary_cache::remove_stale(&root, keep.as_deref());
                Ok(Some(directory))
            }
            Err(error) => {
                shared::log_error!("Failed to cache the user dictionary: {error}");
                Err(match error {
                    PrepareError::Unreadable(file) => vec![file],
                    PrepareError::Failed(_) => Vec::new(),
                })
            }
        }
    }

    /// 途中で panic して中身が半端になったかもしれない状態を捨てる。
    pub fn reset_after_panic(&mut self) {
        self.zenzai_inference_limit = KEYSTROKE_INFERENCE_LIMIT;
        self.clear_text();
        self.unit = Pending::default();
        self.left.clear();
        self.stop_composition();
    }

    /// ニューラル変換を使う設定なら、文を変換するモデル。
    #[cfg(feature = "zenzai")]
    pub fn sentence_model(&self) -> Option<std::sync::Arc<crate::sentence_model::Mitsume>> {
        if !self.uses_zenzai() {
            return None;
        }
        crate::sentence_model::open(&self.paths.model_directory)
    }

    fn options(&self) -> ConvertRequestOptions {
        #[cfg(feature = "zenzai")]
        let zenzai_mode = self.sentence_model().map_or_else(ZenzaiMode::off, |model| {
            let mut mode = ZenzaiMode::on(
                PathBuf::new(),
                self.zenzai_inference_limit,
                true,
                None,
                ZenzaiVersionDependentMode::V3(ZenzaiV3DependentMode {
                    left_side_context: Some(with_profile(&self.settings.profile, &self.context)),
                    ..Default::default()
                }),
            );
            mode.sentence_model = Some(crate::sentence_model::reference(&model));
            mode
        });
        #[cfg(not(feature = "zenzai"))]
        let zenzai_mode = ZenzaiMode::off();

        let mut options = ConvertRequestOptions::new(
            10,
            PredictionMode::AutoMix,
            PredictionMode::Disabled,
            KeyboardLanguage::JaJP,
            false,
            false,
            self.settings.half_katakana,
            if self.learning_enabled() {
                LearningType::InputAndOutput
            } else {
                LearningType::Nothing
            },
            MAX_MEMORY_COUNT,
            false,
            self.learning_directory()
                .unwrap_or_else(|| PathBuf::from("./test")),
            self.user_dictionary_url.clone(),
            self.text_replacer.clone(),
            None,
            zenzai_mode,
            true,
            false,
            TypoCorrectionMode::Automatic,
            Some(Metadata::new("KuzuKey for Windows")),
        );
        options.weak_one_off_katakana = self.settings.learning_threshold <= 1;
        options
    }

    /// 入力中の読み全体を変換するときの設定。直前に確定した文の続きとして変換する。
    fn sentence_options(&self) -> ConvertRequestOptions {
        let mut options = self.options();
        options.left_words = self.left_words();
        options
    }

    fn convert(&mut self) -> proto::ComposingText {
        let hiragana = self.composing_text.convert_target().to_string();
        let input = typed_keys(self.composing_text.input());
        let widths = Widths::of(self.composing_text.input(), self.settings.half_numbers);
        let shown = widths.apply(&hiragana, 0);
        self.corrected_reading = None;
        self.predictions.clear();
        if !self.composing_text.is_at_end_index() {
            self.last_candidates.clear();
            let cursor = self.composing_text.convert_target_cursor_position();
            let after_cursor = characters(&shown)
                .get(usize::try_from(cursor).unwrap_or(0)..)
                .map(|rest| rest.iter().map(Character::as_str).collect())
                .unwrap_or_default();
            return proto::ComposingText {
                hiragana: shown,
                suggestions: Vec::new(),
                after_cursor,
                input,
                prediction_count: 0,
            };
        }

        let mut options = self.sentence_options();
        options.zenzai_mode.defer_pending_input = true;
        let result = self
            .converter
            .request_candidates(&self.composing_text, &options)
            .main_results;
        let first = result.first().map(|candidate| candidate.text.clone());
        let result = with_capitalized(
            with_english_after_katakana(self.usable(result), &hiragana.to_katakana()),
            &self.registered_english,
        );
        let first_dropped = first.as_ref() != result.first().map(|candidate| &candidate.text);

        let mut suggestions: Vec<proto::Suggestion> = Vec::new();
        self.last_candidates.clear();

        let reading_characters = characters(&hiragana);
        let length = reading_characters.len();
        let (within, beyond): (Vec<_>, Vec<_>) = result
            .iter()
            .map(|candidate| (candidate, fitting_count(candidate, length)))
            .partition(|(candidate, fitting)| *fitting == candidate.data.len());

        let mut completions = Completions::new(&self.composing_text);
        for (candidate, fitting) in within.into_iter().chain(beyond) {
            let text = construct_candidate_string(candidate, &reading_characters);
            if suggestions.iter().any(|s| s.text == text) {
                continue;
            }

            let (corresponding_count, subtext) = completions.of(&candidate.composing_count);

            let mut learnable = candidate.clone();
            learnable.data.truncate(fitting);
            let learned = learned(&learnable);
            self.last_candidates
                .push((text.clone(), corresponding_count, learnable));
            suggestions.push(proto::Suggestion {
                text,
                subtext,
                corresponding_count,
                learned,
                reading: candidate_reading(candidate, fitting),
                note: String::new(),
            });
        }

        self.reordered = false;
        self.add_alternatives(&hiragana, &mut suggestions);
        if first_dropped {
            self.lead_with_a_sentence(&hiragana, &mut suggestions);
        }
        self.prefer_dictionary_spelling(&hiragana, &mut suggestions);
        self.lead_with_a_dictionary_word(&hiragana, &mut suggestions);
        if self.settings.typo_correction {
            self.add_correction(&input, &hiragana, &mut suggestions);
        }
        if self.settings.proofreading {
            self.add_proofreading(&mut suggestions);
        }
        self.restore_widths(&widths, &hiragana, &mut suggestions);
        self.apply_kinds(&input, &hiragana, &shown, &mut suggestions);
        self.prefer_volitional(&hiragana, &mut suggestions);
        self.prefer_becoming(&hiragana, &mut suggestions);
        self.add_wide_letters(&hiragana, &mut suggestions);
        self.lead_with_the_choice(&hiragana, &widths, &mut suggestions);
        self.add_dates(&hiragana, &mut suggestions);

        proto::ComposingText {
            hiragana: shown,
            suggestions,
            after_cursor: String::new(),
            input,
            prediction_count: 0,
        }
    }

    /// 全角で打った数字の候補は全角にして、エンジンが返した幅の候補も後ろに残す。
    /// 数字だけの読みは、先頭の候補の両方の幅を並べる。
    fn restore_widths(
        &mut self,
        widths: &Widths,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        if !widths.any_wide() && digits::other_width(reading).is_none() {
            return;
        }
        let pairs: Vec<_> = suggestions
            .drain(..)
            .zip(self.last_candidates.drain(..))
            .collect();
        let mut others = Vec::new();
        for (mut suggestion, mut last) in pairs {
            let original = suggestion.text.clone();
            let skip = digits::count(reading).saturating_sub(digits::count(&suggestion.subtext));
            suggestion.subtext = widths.apply(&suggestion.subtext, skip);
            suggestion.text = widths.apply_candidate(&original, &last.2.data, 0);
            last.0.clone_from(&suggestion.text);
            if suggestion.text != original {
                let mut other = (suggestion.clone(), last.clone());
                other.0.text.clone_from(&original);
                other.1 .0 = original;
                others.push(other);
            }
            if suggestions.iter().all(|s| s.text != suggestion.text) {
                suggestions.push(suggestion);
                self.last_candidates.push(last);
            }
        }
        if digits::other_width(reading).is_some() {
            if let (Some(first), Some(last)) = (suggestions.first(), self.last_candidates.first()) {
                if let Some(text) = digits::other_width(&first.text) {
                    let mut other = (first.clone(), last.clone());
                    other.0.text.clone_from(&text);
                    other.1 .0 = text;
                    others.push(other);
                }
            }
        }
        for (suggestion, last) in others {
            if suggestions.iter().all(|s| s.text != suggestion.text) {
                suggestions.push(suggestion);
                self.last_candidates.push(last);
            }
        }
    }
}

/// 打った文字をつないだもの。
fn typed_keys(input: &[InputElement]) -> String {
    input
        .iter()
        .filter_map(|element| match &element.piece {
            InputPiece::Character(character) => Some(character.as_str()),
            InputPiece::Key { input, .. } => Some(input.as_str()),
            InputPiece::CompositionSeparator => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 学習を 1 回で覚える一時の設定を使うエンジン。
    fn learning_engine(name: &str) -> (Engine, PathBuf) {
        learning_engine_with(name, r#"{"learning":{"enable":true,"threshold":1}}"#)
    }

    fn learning_engine_with(name: &str, settings_json: &str) -> (Engine, PathBuf) {
        let directory = settings_directory(name, settings_json);
        (engine_in(&directory), directory)
    }

    /// `settings_json` を settings.json に書いた一時フォルダー。
    fn settings_directory(name: &str, settings_json: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("kuzukey-{name}-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("settings.json"), settings_json).unwrap();
        directory
    }

    fn engine_in(directory: &Path) -> Engine {
        let storage = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary");
        Engine::new(EnginePaths {
            dictionary_directory: storage.join("azooKey_dictionary_storage/Dictionary"),
            emoji_dictionary_file: storage
                .join("azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E15.1.txt"),
            model_directory: PathBuf::new(),
            settings_file: Some(directory.join("settings.json")),
            history_file: None,
        })
        .unwrap()
    }

    /// 共有を許さずに開き、持っている間はほかから読めなくする。
    fn hold(path: &Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt as _;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .unwrap()
    }

    #[test]
    fn the_installed_dictionaries_of_this_version_are_read() {
        let base = std::env::temp_dir().join(format!("kuzukey-versioned-{}", std::process::id()));
        let dictionary = base.join(format!("Dictionary-{}", env!("CARGO_PKG_VERSION")));
        let emoji = base.join(format!("EmojiDictionary-{}", env!("CARGO_PKG_VERSION")));
        for directory in [&dictionary, &emoji] {
            std::fs::create_dir_all(directory).unwrap();
        }
        let paths = EnginePaths::in_directory(&base, None);
        assert_eq!(paths.dictionary_directory, dictionary);
        assert_eq!(paths.emoji_dictionary_file.parent(), Some(emoji.as_path()));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_panic_restores_the_inference_limit() {
        let (mut engine, directory) = learning_engine("panic-limit");
        engine.zenzai_inference_limit = WHOLE_INFERENCE_LIMIT;
        engine.reset_after_panic();
        assert_eq!(engine.zenzai_inference_limit, KEYSTROKE_INFERENCE_LIMIT);
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn does_not_learn_while_the_settings_have_not_been_read() {
        for (name, json, after) in [
            ("unread-off", r#"{"learning":{"enable":false}}"#, false),
            ("unread-default", "{}", true),
        ] {
            let directory = settings_directory(name, json);
            let held = hold(&directory.join("settings.json"));
            let mut engine = engine_in(&directory);
            assert!(!engine.learning_enabled(), "{name}");
            drop(held);
            engine.refresh_unread(false);
            assert_eq!(engine.learning_enabled(), after, "{name}");
            drop(engine);
            std::fs::remove_dir_all(&directory).unwrap();
        }
    }

    #[test]
    fn reads_the_user_dictionary_again_after_it_could_not_be_read() {
        let (mut engine, directory) = learning_engine("dictionary-retry");
        let path = directory.join(shared::user_dictionary::FILENAME);
        std::fs::write(
            &path,
            r#"{"entries":[{"reading":"ほげふが","word":"再読込の試験語","pos":"noun"}]}"#,
        )
        .unwrap();
        let held = hold(&path);
        engine.reload_user_dictionary();
        drop(held);
        let listed = |engine: &mut Engine| {
            engine.clear_text();
            type_keys(engine, "hogefuga")
                .iter()
                .any(|s| s.text == "再読込の試験語")
        };
        assert!(!listed(&mut engine));
        engine.refresh_unread(false);
        assert!(listed(&mut engine));
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn keeps_the_words_while_the_cache_cannot_be_used() {
        let (mut engine, directory) = learning_engine("cache-unusable");
        let path = directory.join(shared::user_dictionary::FILENAME);
        let save = |word: &str| {
            let json =
                format!(r#"{{"entries":[{{"reading":"ほげふが","word":"{word}","pos":"noun"}}]}}"#);
            std::fs::write(&path, json).unwrap();
        };
        let listed = |engine: &mut Engine, word: &str| {
            engine.clear_text();
            type_keys(engine, "hogefuga").iter().any(|s| s.text == word)
        };
        save("写しの試験語");
        engine.reload_user_dictionary();
        let cache = std::fs::read_dir(directory.join(USER_DICTIONARY_CACHE))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(engine.user_dictionary_url, cache);

        let held = hold(&cache.join("user.louds"));
        engine.reload_user_dictionary();
        assert!(listed(&mut engine, "写しの試験語"));
        save("後から足した語");
        engine.refresh_unread(false);
        assert!(!listed(&mut engine, "後から足した語"));
        save("写しの試験語");
        drop(held);
        engine.refresh_unread(false);
        assert_eq!(engine.user_dictionary_url, cache);
        assert!(listed(&mut engine, "写しの試験語"));

        std::fs::write(cache.join("user.louds"), "x").unwrap();
        std::fs::write(cache.join("other"), "x").unwrap();
        let held = hold(&cache.join("other"));
        engine.reload_user_dictionary();
        assert!(listed(&mut engine, "写しの試験語"));
        drop(held);
        engine.reload_user_dictionary();
        assert_eq!(engine.user_dictionary_url, cache);
        assert!(listed(&mut engine, "写しの試験語"));
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    fn save_word(directory: &Path, word: &str) {
        let json =
            format!(r#"{{"entries":[{{"reading":"ほげふが","word":"{word}","pos":"noun"}}]}}"#);
        std::fs::write(directory.join(shared::user_dictionary::FILENAME), json).unwrap();
    }

    fn listed(engine: &mut Engine, word: &str) -> bool {
        engine.clear_text();
        type_keys(engine, "hogefuga").iter().any(|s| s.text == word)
    }

    fn cache_folder(directory: &Path) -> PathBuf {
        std::fs::read_dir(directory.join(USER_DICTIONARY_CACHE))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| !path.file_name().unwrap().to_string_lossy().starts_with('.'))
            .unwrap()
    }

    #[test]
    fn keeps_the_words_while_a_word_file_cannot_be_read() {
        let (mut engine, directory) = learning_engine("word-file-held");
        save_word(&directory, "本体の試験語");
        engine.reload_user_dictionary();
        let cache = cache_folder(&directory);
        let file = std::fs::read_dir(&cache)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|x| x == "loudstxt3"))
            .unwrap();
        let held = hold(&file);
        engine.reload_user_dictionary();
        assert!(listed(&mut engine, "本体の試験語"));
        drop(held);
        engine.refresh_unread(false);
        assert_eq!(engine.user_dictionary_url, cache);
        assert!(listed(&mut engine, "本体の試験語"));
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    /// `charID.chid` を掴めるように、辞書を写したフォルダーを使うエンジンの場所。
    fn copied_paths(directory: &Path) -> EnginePaths {
        fn copy(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for entry in std::fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                let target = to.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() {
                    copy(&entry.path(), &target);
                } else {
                    std::fs::copy(entry.path(), target).unwrap();
                }
            }
        }
        let storage = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary");
        let dictionary_directory = directory.join("Dictionary");
        copy(
            &storage.join("azooKey_dictionary_storage/Dictionary"),
            &dictionary_directory,
        );
        EnginePaths {
            dictionary_directory,
            emoji_dictionary_file: storage
                .join("azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E15.1.txt"),
            model_directory: PathBuf::new(),
            settings_file: Some(directory.join("settings.json")),
            history_file: None,
        }
    }

    #[test]
    fn keeps_the_cache_while_the_character_table_cannot_be_read() {
        let directory = settings_directory("chid-held", "{}");
        let paths = copied_paths(&directory);
        let char_id = paths.dictionary_directory.join("louds/charID.chid");
        save_word(&directory, "文字表の試験語");
        let mut engine = Engine::new(paths.clone()).unwrap();
        engine.load_config();
        let cache = cache_folder(&directory);
        drop(engine);

        let held = hold(&char_id);
        let mut engine = Engine::new(paths).unwrap();
        engine.load_config();
        assert!(cache.join("complete").is_file());
        drop(held);
        engine.refresh_unread(false);
        assert_eq!(engine.user_dictionary_url, cache);
        assert!(listed(&mut engine, "文字表の試験語"));

        let held = hold(&char_id);
        engine.reload_user_dictionary();
        assert!(cache.join("complete").is_file());
        assert!(listed(&mut engine, "文字表の試験語"));
        drop(held);
        engine.refresh_unread(false);
        assert_eq!(engine.user_dictionary_url, cache);
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn does_not_rewrite_every_time_while_new_files_cannot_be_read() {
        let (mut engine, directory) = learning_engine("tmp-held");
        save_word(&directory, "一時の試験語");
        let writes = std::rc::Rc::new(std::cell::Cell::new(0));
        let held = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let (count, holding) = (writes.clone(), held.clone());
        crate::user_dictionary_cache::AFTER_WRITE.set(Some(Box::new(move |temporary: &Path| {
            count.set(count.get() + 1);
            holding
                .borrow_mut()
                .push(hold(&temporary.join("user.louds")));
        })));
        engine.reload_user_dictionary();
        engine.refresh_unread(false);
        assert_eq!(writes.get(), 1);
        assert!(listed(&mut engine, "一時の試験語"));
        let mut now = Instant::now();
        let cases = [0, 1, 61, 61, 60, 241, 481, 961, 1801, 1801];
        let expected = [2, 2, 3, 3, 4, 5, 6, 7, 8, 9];
        for (seconds, expected) in cases.into_iter().zip(expected) {
            held.borrow_mut().clear();
            now += Duration::from_secs(seconds);
            engine.refresh_unread_at(false, now);
            assert_eq!(writes.get(), expected, "{seconds}");
        }
        engine.refresh_unread_at(true, now);
        assert_eq!(writes.get(), 10);
        crate::user_dictionary_cache::AFTER_WRITE.set(None);
        held.borrow_mut().clear();
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn does_not_reload_the_dictionary_only_because_the_settings_cannot_be_read() {
        let directory = settings_directory("settings-held", "{}");
        save_word(&directory, "設定の試験語");
        let held = hold(&directory.join("settings.json"));
        let mut engine = engine_in(&directory);
        engine.load_config();
        save_word(&directory, "後の語");
        engine.refresh_unread(false);
        assert!(!listed(&mut engine, "後の語"));
        engine.refresh_unread(true);
        assert!(listed(&mut engine, "後の語"));
        drop(held);
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    fn type_keys(engine: &mut Engine, keys: &str) -> Vec<proto::Suggestion> {
        keys.chars()
            .map(|key| engine.append_text(&key.to_string()).suggestions)
            .last()
            .unwrap()
    }

    #[test]
    fn text_sent_at_once_is_the_same_as_typed_keys() {
        let (mut engine, directory) = learning_engine("sent-at-once");
        for keys in ["arigatougozaimasu", "kusawwww", "nwwa", "１ji"] {
            let mut typed = None;
            for key in keys.chars() {
                typed = Some(engine.append_text(&key.to_string()));
            }
            let typed = typed.unwrap();
            engine.clear_text();
            let sent = engine.append_text(keys);
            engine.clear_text();
            assert_eq!(sent.hiragana, typed.hiragana, "{keys}");
            assert_eq!(sent.input, typed.input, "{keys}");
            assert_eq!(
                sent.suggestions[0].text, typed.suggestions[0].text,
                "{keys}"
            );
        }
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    fn find(suggestions: &[proto::Suggestion], text: &str) -> (i32, i32) {
        let index = suggestions.iter().position(|s| s.text == text).unwrap();
        (index as i32, suggestions[index].corresponding_count)
    }

    fn commit(engine: &mut Engine, keys: &str, text: &str) {
        let (index, _) = find(&type_keys(engine, keys), text);
        engine.commit_text(text, index);
    }

    /// 「旅行に行こう」を打って「旅行に」だけを確定し、残りの候補を返す。
    fn commit_head(engine: &mut Engine) -> Vec<proto::Suggestion> {
        let (index, offset) = find(&type_keys(engine, "ryokouniikou"), "旅行に");
        engine.shrink_text(offset, "旅行に", index).suggestions
    }

    /// 学習を保存して、覚えた語に `word` を含むものがあるか。
    ///
    /// 覚えた「に東京」は、変換の候補では「に」と「東京」の組と同じ表記なので区別できない。
    /// 保存したファイル（語を UTF-8 で持つ）を調べる。
    fn memorized(engine: &mut Engine, word: &str) -> bool {
        engine.save_learning();
        let learning = engine.learning_directory().unwrap();
        std::fs::read_dir(learning).unwrap().any(|entry| {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            bytes
                .windows(word.len())
                .any(|window| window == word.as_bytes())
        })
    }

    #[test]
    fn joins_the_words_of_one_input_when_learning() {
        let (mut engine, directory) = learning_engine("join");
        let (index, offset) = find(&type_keys(&mut engine, "ryokounitoukyou"), "旅行に");
        let rest = engine.shrink_text(offset, "旅行に", index).suggestions;
        let (index, _) = find(&rest, "東京");
        engine.commit_text("東京", index);
        assert!(memorized(&mut engine, "に東京"));
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn does_not_join_words_across_a_cancel() {
        let (mut engine, directory) = learning_engine("cancel");
        commit_head(&mut engine);
        engine.commit_text("", 0);
        commit(&mut engine, "toukyou", "東京");
        assert!(memorized(&mut engine, "東京"));
        assert!(!memorized(&mut engine, "に東京"));
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn does_not_join_words_across_an_unknown_text() {
        let (mut engine, directory) = learning_engine("unknown");
        commit_head(&mut engine);
        engine.shrink_text(4, "", 0);
        commit(&mut engine, "toukyou", "東京");
        assert!(memorized(&mut engine, "東京"));
        assert!(!memorized(&mut engine, "に東京"));
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    /// 始めたときの表示と違う変換は、見せていないので、直しても忘れる対象にしない。
    #[test]
    fn a_conversion_that_was_not_shown_is_not_rejected() {
        let (mut engine, directory) = learning_engine("not-shown");
        type_keys(&mut engine, "ryokouniiku");
        let mut clauses = engine.start_clauses(true).unwrap();
        let shown = clauses.origin.as_ref().unwrap().candidate.clone();
        assert!(shown.is_some());
        let mut other = shown.unwrap();
        other.data.truncate(1);
        engine.mark_origin(&mut clauses, Kind::Clauses, Some(other));
        assert!(clauses.origin.unwrap().candidate.is_none());
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    /// 途中まで打って出る予測の表示が読み全体の変換と同じになっても、選べば読み全体の語を覚える。
    #[test]
    fn a_sentence_shown_by_a_prediction_keeps_all_of_its_words() {
        let (mut engine, directory) = learning_engine("same-text");
        let (keys, reading, text) = ("ryokouniiku", "りょこうにいく", "旅行に行く");
        let mut suggestions = type_keys(&mut engine, keys);
        let mut suggestions = suggestions.split_off(engine.predictions.len());
        let at = suggestions.iter().position(|s| s.text == text).unwrap();
        engine.last_candidates[at].2.data.truncate(1);
        assert!(!reads_as(&engine.last_candidates[at].2, reading));
        engine.add_alternatives(reading, &mut suggestions);
        let at = suggestions.iter().position(|s| s.text == text).unwrap();
        assert!(reads_as(&engine.last_candidates[at].2, reading));
        assert_eq!(suggestions.iter().filter(|s| s.text == text).count(), 1);
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_failed_save_of_the_learning_data_is_tried_again() {
        let (mut engine, directory) = learning_engine("failed-save");
        commit(&mut engine, "toukyou", "東京");
        let blocker = engine.learning_directory().unwrap().join("memory.louds.2");
        std::fs::create_dir_all(&blocker).unwrap();
        engine.save_learning();
        assert!(engine.request_save());

        std::fs::remove_dir(&blocker).unwrap();
        assert!(memorized(&mut engine, "東京"));
        assert!(!engine.request_save());
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_forgetting_that_stopped_halfway_is_finished_by_the_next_save() {
        use std::os::windows::fs::OpenOptionsExt;

        let (mut engine, directory) = learning_engine("failed-forget");
        commit(&mut engine, "toukyou", "東京");
        assert!(memorized(&mut engine, "東京"));
        assert!(!engine.request_save());
        let suggestions = engine.append_text("toukyou").suggestions;
        let index = suggestions.iter().position(|s| s.text == "東京").unwrap();
        let memory = engine.learning_directory().unwrap();
        let lock = |name| {
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(memory.join(name))
                .unwrap()
        };
        let index = index.try_into().unwrap();
        let held = lock("memory.memorymetadata");
        assert!(engine.forget_candidate(index, "東京").is_err());
        assert!(!memory.join(".pause").exists());
        drop(held);
        let held = lock("memory.louds");
        assert!(engine.forget_candidate(index, "東京").is_err());
        assert!(memory.join(".pause").exists());
        assert!(engine.request_save());

        drop(held);
        engine.save_learning();
        assert!(!memory.join(".pause").exists());
        assert!(engine.forget_candidate(index, "東京").unwrap());
        assert!(!engine.forget_candidate(index, "東京").unwrap());
        assert!(!memorized(&mut engine, "東京"));
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_failed_forgetting_still_clears_the_selection_counts() {
        use std::os::windows::fs::OpenOptionsExt;

        let (mut engine, directory) = learning_engine_with(
            "failed-forget-count",
            r#"{"learning":{"enable":true,"threshold":2}}"#,
        );
        commit(&mut engine, "toukyou", "東京");
        commit(&mut engine, "toukyou", "東京");
        assert!(memorized(&mut engine, "東京"));
        let suggestions = engine.append_text("toukyou").suggestions;
        let index = suggestions.iter().position(|s| s.text == "東京").unwrap();
        let memory = engine.learning_directory().unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(memory.join("memory.louds"))
            .unwrap();
        assert!(engine
            .forget_candidate(index.try_into().unwrap(), "東京")
            .is_err());
        drop(held);
        engine.save_learning();
        assert!(!memorized(&mut engine, "東京"));
        assert!(!engine.selections.reaches("トウキョウ", "東京", 2));
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn learns_a_wide_digit_reading_committed_as_typed_with_half_candidates() {
        let (mut engine, directory) = learning_engine_with(
            "wide-digit",
            r#"{"learning":{"enable":true,"threshold":1},"candidates":{"number_width":"half"}}"#,
        );
        let suggestions = type_keys(&mut engine, "３dai");
        assert!(suggestions.iter().any(|s| s.text == "3だい"));
        let (index, _) = find(&suggestions, "3だい");
        engine.commit_text("３だい", index);
        assert_eq!(
            engine.history.matches("3だ", 1, 3),
            [("3だい".to_string(), "３だい".to_string())]
        );
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn keeps_the_context_across_an_empty_commit() {
        let (mut engine, directory) = learning_engine("empty-commit");
        engine.set_context("前の文", "");
        engine.commit_text("", 0);
        assert_eq!(engine.context(), "前の文");
        drop(engine);
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
