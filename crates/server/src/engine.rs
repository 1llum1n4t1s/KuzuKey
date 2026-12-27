//! 変換エンジンと、入力中の状態。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use kana_kanji_converter::converter_api::convert_request_options::{Metadata, ZenzaiMode};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::{
    Candidate, ConversionSessionID, ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage,
    PredictionMode, TypoCorrectionMode, ZenzaiV3DependentMode, ZenzaiVersionDependentMode,
};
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
    with_english_after_katakana, Completions,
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
use kana_kanji_converter::dictionary_management::entry::{
    DicdataElement, DicdataElementMetadata, MIDData,
};

mod alternatives;
mod chosen;
mod clause_edit;
mod correction;
mod correction_records;
mod dictionary_words;
mod kinds;
mod learning;
mod left;
mod predictions;
mod proofreading;
mod reconversion;
mod volitional;

use correction::Correction;
use dictionary_words::is_kanji;
use kinds::{has_kana, is_kana, romaji};

/// server が起動時に読むファイルの場所。
#[derive(Clone, Debug)]
pub struct EnginePaths {
    pub dictionary_directory: PathBuf,
    pub emoji_dictionary_file: PathBuf,
    pub zenzai_weight_file: PathBuf,
    pub settings_file: Option<PathBuf>,
    /// 入力の履歴。None ならファイルに残さない
    pub history_file: Option<PathBuf>,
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
            history_file: None,
        }
    }
}

/// 打鍵ごとの変換で使う Zenzai の推論回数。1 回なので、モデルが 1 字目で辞書の先頭候補を断ると、
/// その字で始まる辞書の最良の列を見直さずに先頭に出す（ADR-041）。
const KEYSTROKE_INFERENCE_LIMIT: isize = 1;

/// 再変換と、Space 変換で読み全体を引き直すときの Zenzai の推論回数。利用者が明示的に求める変換なので、
/// 打鍵ごとの変換より時間をかけて、モデルの断った字の後を探し直す（docs/design/zenzai-inference.md）。
const WHOLE_INFERENCE_LIMIT: isize = 4;

pub struct Engine {
    converter: KanaKanjiConverter,
    composing_text: ComposingText,
    context: String,
    right_context: String,
    /// 入力中の読みのすぐ左に確定した単語（新しいものほど後ろ）。左の文章と合わなくなったら捨てる
    left: Vec<DicdataElement>,
    settings: ZenzaiSettings,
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
    /// 次の変換で使う Zenzai の推論回数
    zenzai_inference_limit: isize,
    /// 直前に辞書だけで変換した先頭。打ちかけのローマ字が残る打鍵で使う（`dictionary_words.rs`）
    dictionary_top: Option<Candidate>,
    /// 先頭の候補を並べ直した（`dictionary_words.rs`・`volitional.rs`）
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
    /// client が予測の付いた一覧に対応している
    client_predictions: bool,
    /// パスワードの欄など、入力を覚えない欄
    private_input: bool,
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
            println!("This build does not include Zenzai");
        }

        let mut engine = Self {
            converter: converter_with_dictionary_directory(&paths.dictionary_directory, true),
            composing_text: ComposingText::default(),
            context: String::new(),
            right_context: String::new(),
            left: Vec::new(),
            settings: ZenzaiSettings::default(),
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
            client_predictions: false,
            private_input: false,
            client_fresh: false,
            predictions: Vec::new(),
            history: History::default(),
            corrections: Corrections::default(),
            unit: Pending::default(),
        };
        engine.history = History::new(engine.paths.history_file.clone());
        // 入力した文を含むので、入力の履歴と同じ場所に置く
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
        // 学習ファイルが壊れていると、ここで panic しうる。起動のたびに終了しないよう、
        // 変換中の panic と同じく、状態を捨てて続ける（panic の場所は `shared::log` のフックが残す）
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
        self.insert_typed(text);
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
        self.learning_enabled() && !self.private_input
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
            if self.records_learning() {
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
        // そのまま入れた「ww」に母音が続くときは、ローマ字の「っわ」などに読み直す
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
        // 数字の幅の違い（`candidates.number_width` が半角のとき、全角のまま確定する）は、同じ確定として扱う
        let same = self.clauses.as_ref().is_some_and(|clauses| {
            let text = clauses.text(&widths);
            text == committed_text || digits::half(&text) == digits::half(committed_text)
        });
        if !same {
            self.drop_clauses();
        }
        let words = match self.clauses.take() {
            Some(clauses) => {
                self.learn_clauses(&clauses);
                // 日付にしたのは、変換の訂正ではない
                let dated = clauses.units.iter().any(|unit| {
                    unit.chosen()
                        .is_some_and(|choice| dates::is_date(&unit.reading, &choice.text))
                }) || clauses.origin.as_ref().is_some_and(|origin| origin.dated);
                if !dated {
                    self.record_clauses(&clauses, committed_text);
                }
                if let Some(origin) = clauses.origin.as_ref().filter(|_| !dated) {
                    // 文書の中の文字列の再変換は、前後の文章に合わせた選び直しなので数えない
                    if clauses.units.len() == 1
                        && origin.kind == Kind::Clauses
                        && origin.reading == reading
                    {
                        self.note_choice(&reading, &origin.text, committed_text, &clauses.words());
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
                clauses.words()
            }
            None => match self.learn(committed_text, None, index) {
                // 日付を選んだのは変換の訂正ではなく、後の日には古くなるので、履歴にも残さない
                Some((None, _)) if dates::is_date(&reading, committed_text) => {
                    self.unit.invalidate();
                    Vec::new()
                }
                Some((predicted, words)) => {
                    self.note_listed_choice(&reading, committed_text, index, &words);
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
                    words
                }
                None => {
                    // 空は取り消しで、確定済みの分は覚える
                    if !committed_text.is_empty() {
                        self.unit.invalidate();
                    }
                    Vec::new()
                }
            },
        };
        self.record_unit();
        // 始まりの `ClearText` より後は、次に受け取るまで対応していないとみなす
        // （前後の文章を送らない古い DLL に、予測を返さない）
        if !std::mem::take(&mut self.client_fresh) {
            self.client_predictions = false;
            self.private_input = false;
        }
        self.extend_left(committed_text, words);
        // 学習した内容が、同じ入力の次の変換に反映されるよう、前の変換の結果を捨てる。
        // 取り消しと次の入力の始まり（空の文字列）では、前に覚えた語と次の語をつなげないために捨てる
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
        // 候補に無い文字列（F6〜F10 の表示）を確定すると、空で来る
        if committed_text.is_empty() {
            self.forget_left();
        }
        let learned = self.learn(committed_text, Some(offset), index);
        let (predicted, words) = match learned {
            Some((predicted, words)) => (Some(predicted), words),
            None => (None, Vec::new()),
        };
        // 覚える候補が無い文字列を挟んで、前後の語をつなげて覚えないようにする
        if words.is_empty() {
            self.stop_composition();
        }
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
        // 予測は、打った読みの続きまで読む
        let dated = !matches!(predicted, Some(Some(_))) && dates::is_date(&before, committed_text);
        if let Some(predicted) = predicted.as_ref().filter(|_| !dated) {
            let partial = !self.composing_text.convert_target().is_empty();
            if !partial {
                self.note_listed_choice(&before, committed_text, index, &words);
            }
            self.record_listed(
                &before,
                predicted.as_deref(),
                committed_text,
                index,
                partial,
            );
            // 候補を選んだまま続きを打つと、全体の確定もここに来る。忘れる前の変換の計算は使い回さない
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
        if dated {
            self.unit.invalidate();
        }
        // 全体を使う確定（予測を選んで打ち続けたときなど）は、ここで 1 回の入力が終わる
        if self.composing_text.convert_target().is_empty() {
            self.record_unit();
        }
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
    }

    pub fn load_config(&mut self) {
        let used_zenzai = self.uses_zenzai();
        if let Some(path) = &self.paths.settings_file {
            self.settings.load(path);
        }
        self.correction = None;
        self.scored_readings.clear();
        // 切り替わる前の文脈は、別の文書のものかもしれないので使わない
        if self.uses_zenzai() != used_zenzai {
            self.context.clear();
            self.right_context.clear();
        }
        self.reload_user_dictionary();
    }

    /// ユーザー辞書のファイルが変わったときに、辞書を読み直す（設定の更新と、他の PC との同期の後）。
    pub fn reload_user_dictionary(&mut self) {
        self.scored_readings.clear();
        self.load_user_dictionary();
        self.forget_alternatives();
    }

    /// Zenzai で変換するか。
    pub fn uses_zenzai(&self) -> bool {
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
                    shared::log_error!("Failed to parse the user dictionary");
                    return;
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(error) => {
                shared::log_error!("Failed to read the user dictionary: {error}");
                return;
            }
        };
        let (words, shortcuts) = crate::user_words::elements(&dictionary);
        let (louds_words, dynamic_words) =
            self.converter.split_user_dictionary_entries(words.clone());
        let (louds_shortcuts, dynamic_shortcuts) = self
            .converter
            .split_user_dictionary_entries(shortcuts.clone());
        match self.write_user_dictionary_cache(&louds_words, &louds_shortcuts) {
            // LOUDS に書ける語はファイルから引き、書けない語だけを動的に入れる
            Some(directory) => {
                self.converter
                    .import_dynamic_user_dictionary(dynamic_words, dynamic_shortcuts);
                self.use_user_dictionary_url(directory);
            }
            // LOUDS にできないときは、全語を動的に入れる
            None => {
                self.converter
                    .import_dynamic_user_dictionary(words, shortcuts);
                self.use_user_dictionary_url(PathBuf::from(NO_USER_DICTIONARY));
            }
        }
    }

    /// エンジンが引くユーザー辞書の場所を変え、前の場所の LOUDS とシャードを捨てさせる。
    fn use_user_dictionary_url(&mut self, url: PathBuf) {
        self.converter.update_user_dictionary_url(&url, true);
        self.user_dictionary_url = url;
    }

    /// LOUDS に書ける語を `user_dictionary_cache` に書き出し、そのフォルダーを返す。
    /// 古いフォルダーは消す。作れなかったとき（と、書ける語が無いとき）は `None`。
    fn write_user_dictionary_cache(
        &self,
        words: &[DicdataElement],
        shortcuts: &[DicdataElement],
    ) -> Option<PathBuf> {
        let root = self.data_directory()?.join(USER_DICTIONARY_CACHE);
        if words.is_empty() && shortcuts.is_empty() {
            crate::user_dictionary_cache::remove_stale(&root, None);
            return None;
        }
        let char_id_file = self.paths.dictionary_directory.join("louds/charID.chid");
        let prepared = std::fs::read(&char_id_file).and_then(|char_id| {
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
                Some(directory)
            }
            Err(error) => {
                shared::log_error!("Failed to cache the user dictionary: {error}");
                None
            }
        }
    }

    /// 途中で panic して中身が半端になったかもしれない状態を捨てる。
    pub fn reset_after_panic(&mut self) {
        self.clear_text();
        self.unit = Pending::default();
        self.left.clear();
        self.stop_composition();
    }

    fn options(&self) -> ConvertRequestOptions {
        let zenzai_mode = if self.uses_zenzai() {
            ZenzaiMode::on(
                self.paths.zenzai_weight_file.clone(),
                self.zenzai_inference_limit,
                true,
                None,
                ZenzaiVersionDependentMode::V3(ZenzaiV3DependentMode {
                    profile: Some(self.settings.profile.clone()),
                    left_side_context: Some(self.context.clone()),
                    right_side_context: Some(self.right_context.clone())
                        .filter(|context| !context.is_empty()),
                    ..Default::default()
                }),
            )
        } else {
            ZenzaiMode::off()
        };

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
        // 2 回目以降で覚える設定では、届いた回数だけ確定した語しか覚えない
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
        // 全角で打った数字は、表示を全角に戻す
        let widths = Widths::of(self.composing_text.input(), self.settings.half_numbers);
        let shown = widths.apply(&hiragana, 0);
        // カーソルが途中の間は、変換しない（候補はカーソルより後を扱えない）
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
        // 打鍵ごとの変換だけ、ローマ字の打ちかけが残るときに推論せず、前の打鍵の先頭の候補を引き継ぐ
        // （ADR-051）。Space や文節の操作など、利用者が明示的に変換する経路には入れない
        options.zenzai_mode.defer_pending_input = true;
        let result = self
            .converter
            .request_candidates(&self.composing_text, &options)
            .main_results;
        let first = result.first().map(|candidate| candidate.text.clone());
        let result = with_capitalized(with_english_after_katakana(
            self.usable(result),
            &hiragana.to_katakana(),
        ));
        // 先頭の候補が、使えない文字のために消えたか
        let first_dropped = first.as_ref() != result.first().map(|candidate| &candidate.text);

        let mut suggestions: Vec<proto::Suggestion> = Vec::new();
        self.last_candidates.clear();

        // 打った読みより先まで読む候補（予測）は、表示が打ったかなに戻る。先頭に出ないように
        // 読みに収まる候補の後ろへ回し、打っていない語は学習の対象から外す
        let reading_characters = characters(&hiragana);
        let length = reading_characters.len();
        let (within, beyond): (Vec<_>, Vec<_>) = result
            .iter()
            .map(|candidate| (candidate, fitting_count(candidate, length)))
            .partition(|(candidate, fitting)| *fitting == candidate.data.len());

        let mut completions = Completions::new(&self.composing_text);
        for (candidate, fitting) in within.into_iter().chain(beyond) {
            let text = construct_candidate_string(candidate, &reading_characters);
            // 同じ文字列の候補は、最初のものだけを返す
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
        if self.settings.typo_correction {
            self.add_correction(&input, &hiragana, &mut suggestions);
        }
        if self.settings.proofreading {
            self.add_proofreading(&mut suggestions);
        }
        self.restore_widths(&widths, &hiragana, &mut suggestions);
        self.apply_kinds(&input, &hiragana, &shown, &mut suggestions);
        self.prefer_volitional(&hiragana, &mut suggestions);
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
        // 直す幅が無い（候補の文字列の重なりは、足す側で除いてある）
        if !widths.any_wide() && digits::other_width(reading).is_none() {
            return;
        }
        // `suggestions` と `last_candidates` は同じ順に並ぶ
        let pairs: Vec<_> = suggestions
            .drain(..)
            .zip(self.last_candidates.drain(..))
            .collect();
        let mut others = Vec::new();
        for (mut suggestion, mut last) in pairs {
            let original = suggestion.text.clone();
            // 漢数字の候補は数字を含まないので、残りの読みの位置は読み全体から数える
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
        let directory =
            std::env::temp_dir().join(format!("kuzukey-{name}-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let settings = directory.join("settings.json");
        std::fs::write(&settings, settings_json).unwrap();
        let storage = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary");
        let engine = Engine::new(EnginePaths {
            dictionary_directory: storage.join("azooKey_dictionary_storage/Dictionary"),
            emoji_dictionary_file: storage
                .join("azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E15.1.txt"),
            zenzai_weight_file: PathBuf::new(),
            settings_file: Some(settings),
            history_file: None,
        })
        .unwrap();
        (engine, directory)
    }

    fn type_keys(engine: &mut Engine, keys: &str) -> Vec<proto::Suggestion> {
        keys.chars()
            .map(|key| engine.append_text(&key.to_string()).suggestions)
            .last()
            .unwrap()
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
        // 残りの「いこう」を、候補に無い表示（F7 など）で確定する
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
        // 一覧の先頭には予測が付くので、変換の候補だけにする
        let mut suggestions = suggestions.split_off(engine.predictions.len());
        let at = suggestions.iter().position(|s| s.text == text).unwrap();
        // 「旅行に」の後ろを予測した候補は、打っていない語を外してある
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
        // 書きかけの名前にフォルダーを置いて、書けなくする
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
        // 読めなければ何も書かれない
        let held = lock("memory.memorymetadata");
        assert!(engine.forget_candidate(index, "東京").is_err());
        assert!(!memory.join(".pause").exists());
        drop(held);
        // 最後に書くファイルを掴んで、コピーの途中で失敗させる
        let held = lock("memory.louds");
        assert!(engine.forget_candidate(index, "東京").is_err());
        assert!(memory.join(".pause").exists());
        assert!(engine.request_save());

        drop(held);
        engine.save_learning();
        assert!(!memory.join(".pause").exists());
        assert!(engine.forget_candidate(index, "東京").unwrap());
        // 忘れ終えていれば、失敗とは区別する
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
        // 忘れた語は、またしきい値の回数だけ選ぶまで覚えない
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
        // 全角で打った数字を含む読みを、候補の数字が半角でも、打った表示のまま確定する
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
