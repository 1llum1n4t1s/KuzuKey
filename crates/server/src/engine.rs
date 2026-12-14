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
use kana_kanji_converter::input_management::composing_text::{ComposingCount, ComposingText};
use kana_kanji_converter::input_management::input_piece::InputPiece;
use kana_kanji_converter::input_management::{InputElement, InputStyle};
use kana_kanji_converter_default_dictionary::{
    converter_with_dictionary_directory, text_replacer_with_emoji_dictionary_file,
};
use shared::proto;
use shared::proto::edit_clauses_request::Action;
use swift_utils::string_utils::StringUtils;
use swift_utils::{characters, Character};

use crate::candidate::{construct_candidate_string, shrink_count, wire_count};
use crate::clauses::{divide, joined, reads_as, split_clauses, Choice, ClauseConversion, Unit};
use crate::settings::ZenzaiSettings;
use crate::typo;

/// server が起動時に読むファイルの場所。
/// 打ち間違いの補正で、変換して比べる読みの数の上限。
const CORRECTION_LIMIT: usize = 24;
/// 補正した読みを採る、1 文字あたりの辞書の点数の下限。
const MINIMUM_VALUE_PER_CHARACTER: f32 = -3.5;

/// ローマ字をかなにする。
fn kana(keys: &str) -> String {
    let mut composing_text = ComposingText::default();
    composing_text.insert_str_at_cursor_position(keys, &InputStyle::Roman2Kana);
    composing_text.convert_target().to_string()
}

#[derive(Clone)]
struct Correction {
    text: String,
    reading: String,
    candidate: Candidate,
}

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
    right_context: String,
    settings: ZenzaiSettings,
    text_replacer: TextReplacer,
    paths: EnginePaths,
    /// 直前に返した候補の (表示した文字列, `corresponding_count`, 候補)。確定した候補の学習と `ShrinkText` に使う
    last_candidates: Vec<(String, i32, Candidate)>,
    /// 直前に調べた打鍵と、その打ち間違いの補正
    correction: Option<(String, Option<Correction>)>,
    /// 補正した候補を先頭に出しているときの、直した読み
    corrected_reading: Option<String>,
    /// 文節変換の状態。入力が変わったら捨てる
    clauses: Option<ClauseConversion>,
    /// まだファイルに書いていない学習があるか
    learning_unsaved: bool,
    /// 学習の保存を予約したか
    save_requested: bool,
}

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
            right_context: String::new(),
            settings: ZenzaiSettings::default(),
            text_replacer: text_replacer_with_emoji_dictionary_file(
                paths.emoji_dictionary_file.clone(),
            ),
            paths,
            last_candidates: Vec::new(),
            correction: None,
            corrected_reading: None,
            clauses: None,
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
        self.clauses = None;
        let style = self.style_for(text);
        self.composing_text
            .insert_str_at_cursor_position(text, &style);
        self.convert()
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
        self.clauses = None;
        self.composing_text.delete_backward_from_cursor_position(1);
        self.convert()
    }

    pub fn move_cursor(&mut self, offset: i32) -> proto::ComposingText {
        self.clauses = None;
        self.composing_text
            .move_cursor_from_cursor_position(offset as isize);
        self.convert()
    }

    pub fn clear_text(&mut self) {
        self.composing_text = ComposingText::default();
        self.last_candidates.clear();
        self.correction = None;
        self.corrected_reading = None;
        self.clauses = None;
    }

    /// 入力全体を確定する。確定した候補を学習してから、入力を空にする。
    /// 文節変換の結果をそのまま確定したときは、文節ごとに選んだ候補を学習する。
    pub fn commit_text(&mut self, committed_text: &str, index: i32) {
        match self
            .clauses
            .take()
            .filter(|clauses| clauses.text() == committed_text)
        {
            Some(clauses) => self.learn_clauses(&clauses),
            None => self.learn(committed_text, None, index),
        }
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

    /// 各文節の選んだ候補を、前から順に学習する。
    fn learn_clauses(&mut self, clauses: &ClauseConversion) {
        if !self.learning_enabled() {
            return;
        }
        for candidate in clauses
            .units
            .iter()
            .filter_map(|unit| unit.chosen()?.candidate.as_ref())
        {
            // 前の文節を覚えたままだと、エンジンは 2 つの文節をつないだ語も学習し、
            // 次の文節変換で 1 文節にまとまってしまうので、文節ごとに切り離す
            self.converter.stop_composition();
            self.converter.update_learning_data(candidate);
            self.learning_unsaved = true;
        }
    }

    /// 文節変換の開始と操作。文節の状態が無いときの操作は、空の応答を返す。
    pub fn edit_clauses(&mut self, action: Action, value: i32) -> proto::EditClausesResponse {
        match action {
            Action::Start => self.clauses = self.start_clauses(value != 0),
            Action::Cancel => {
                self.clauses = None;
                return proto::EditClausesResponse {
                    composing_text: Some(self.convert()),
                    ..Default::default()
                };
            }
            Action::Focus
            | Action::Resize
            | Action::Select
            | Action::SetText
            | Action::CommitFirst
            | Action::DeleteChar
            | Action::DeleteClause
            | Action::Insert => {}
        }
        let Some(mut clauses) = self.clauses.take() else {
            return proto::EditClausesResponse::default();
        };

        let offset = isize::try_from(value).unwrap_or(0);
        match action {
            Action::Focus => {
                let count = clauses.units.len();
                // 1 つずつ移るときは、端の先は反対の端。それより大きな値は端まで
                clauses.focus = if value.unsigned_abs() == 1 && count > 0 {
                    (clauses.focus + count).saturating_add_signed(offset) % count
                } else {
                    clauses
                        .focus
                        .saturating_add_signed(offset)
                        .min(count.saturating_sub(1))
                };
            }
            Action::CommitFirst => self.commit_first_clause(&mut clauses),
            Action::Resize => self.resize_clause(&mut clauses, offset),
            Action::Select => {
                if let Some(unit) = clauses.units.get_mut(clauses.focus) {
                    unit.selected = usize::try_from(value)
                        .unwrap_or(0)
                        .min(unit.choices.len().saturating_sub(1));
                }
            }
            Action::DeleteChar => self.delete_clause_char(&mut clauses),
            Action::DeleteClause => self.delete_clause(&mut clauses),
            Action::Start | Action::Cancel | Action::SetText | Action::Insert => {}
        }

        // 全部消したときは、文節の状態を残さない。空の `composing_text` を付けて、
        // 状態が無いときの空の応答と区別する
        if clauses.units.is_empty() {
            return proto::EditClausesResponse {
                composing_text: Some(proto::ComposingText::default()),
                ..Default::default()
            };
        }
        self.clause_response(clauses)
    }

    /// 注目文節の表示の末尾の 1 字を消す。読みの末尾と同じ字なら、読みからも消す。
    fn delete_clause_char(&mut self, clauses: &mut ClauseConversion) {
        let Some(unit) = clauses.units.get_mut(clauses.focus) else {
            return;
        };
        let mut text = characters(unit.chosen().map_or(&unit.reading, |choice| &choice.text));
        let removed = text.pop();
        if text.is_empty() {
            self.delete_clause(clauses);
            return;
        }
        let text: String = text.iter().map(ToString::to_string).collect();
        let mut reading = characters(&unit.reading);
        // 読みは 1 字残す（候補を並べ直せるように）
        let trimmed = reading.len() > 1 && reading.last() == removed.as_ref();
        let focus = clauses.focus;
        let end = reading_end(clauses, focus);
        let before = readings(clauses);
        if let Some(unit) = clauses.units.get_mut(focus) {
            if trimmed {
                reading.pop();
                unit.reading = reading.iter().map(ToString::to_string).collect();
            }
            self.rechoose(unit, &text);
        }
        if trimmed {
            self.delete_reading(clauses, &before, end, 1);
        }
    }

    /// 注目文節の末尾に `text` を打ち足す（Microsoft IME の Esc・Backspace の後の入力）。
    /// 後ろの文節は変換したまま残す。文節の状態が無ければ空の応答。
    pub fn insert_into_clause(&mut self, text: &str) -> proto::EditClausesResponse {
        let Some(mut clauses) = self.clauses.take() else {
            return proto::EditClausesResponse::default();
        };
        let focus = clauses.focus;
        let Some((mut shown, old)) = clauses.units.get(focus).map(|unit| {
            let shown = unit.chosen().map_or(&unit.reading, |choice| &choice.text);
            (characters(shown), characters(&unit.reading))
        }) else {
            self.clauses = Some(clauses);
            return proto::EditClausesResponse::default();
        };
        let end = reading_end(&clauses, focus);
        let readings = readings(&clauses);
        let total = characters(&readings).len();
        // 打ち間違いを直した読みで区切ったときは、直した読みに置き換える
        if self.composing_text.convert_target() != readings {
            self.composing_text = ComposingText::default();
            self.composing_text
                .insert_str_at_cursor_position(&readings, &InputStyle::Direct);
        }
        let after = isize::try_from(total.saturating_sub(end)).unwrap_or(0);
        self.composing_text
            .move_cursor_from_cursor_position(isize::MAX);
        self.composing_text.move_cursor_from_cursor_position(-after);
        let style = self.style_for(text);
        self.composing_text
            .insert_str_at_cursor_position(text, &style);
        self.composing_text
            .move_cursor_from_cursor_position(isize::MAX);
        self.last_candidates.clear();
        self.correction = None;
        self.corrected_reading = None;

        let target = characters(self.composing_text.convert_target());
        let new_end = (end + target.len()).saturating_sub(total);
        let start = end.saturating_sub(old.len());
        let new = target.get(start..new_end).unwrap_or_default();
        // ローマ字がかなになると、末尾の字が置き換わる
        let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        shown.truncate(shown.len().saturating_sub(old.len() - same));
        shown.extend(new.iter().skip(same).cloned());
        if let Some(unit) = clauses.units.get_mut(focus) {
            unit.reading = new.iter().map(ToString::to_string).collect();
            let shown: String = shown.iter().map(ToString::to_string).collect();
            self.rechoose(unit, &shown);
        }
        self.clause_response(clauses)
    }

    /// 注目文節を、読みごと消す。
    fn delete_clause(&mut self, clauses: &mut ClauseConversion) {
        if clauses.focus >= clauses.units.len() {
            return;
        }
        let end = reading_end(clauses, clauses.focus);
        let before = readings(clauses);
        let removed = clauses.units.remove(clauses.focus);
        clauses.focus = clauses.focus.min(clauses.units.len().saturating_sub(1));
        self.delete_reading(clauses, &before, end, characters(&removed.reading).len());
    }

    /// 変換対象の、`end` 字目までの `count` 字を消す。`before` は消す前の読み全体、
    /// `clauses` は消した後の文節。
    fn delete_reading(
        &mut self,
        clauses: &ClauseConversion,
        before: &str,
        end: usize,
        count: usize,
    ) {
        let total = characters(before).len();
        if self.composing_text.convert_target() == before && end <= total {
            let after = isize::try_from(total - end).unwrap_or(0);
            self.composing_text.move_cursor_from_cursor_position(-after);
            self.composing_text
                .delete_backward_from_cursor_position(isize::try_from(count).unwrap_or(0));
            self.composing_text.move_cursor_from_cursor_position(after);
        } else {
            // 打ち間違いを直した読みで区切ったときは、直した読みに置き換える
            self.composing_text = ComposingText::default();
            self.composing_text
                .insert_str_at_cursor_position(&readings(clauses), &InputStyle::Direct);
        }
        self.last_candidates.clear();
        self.correction = None;
        self.corrected_reading = None;
    }

    /// 注目文節の文字列を `text` にする（F6〜F10・無変換）。文節の状態が無ければ空の応答。
    pub fn set_clause_text(&mut self, text: &str) -> proto::EditClausesResponse {
        let Some(mut clauses) = self.clauses.take() else {
            return proto::EditClausesResponse::default();
        };
        if let Some(unit) = clauses.units.get_mut(clauses.focus) {
            self.choose_text(unit, text);
        }
        self.clause_response(clauses)
    }

    /// 文節の候補を並べたうえで、`text` を選ぶ（無ければ候補の末尾に足す）。
    fn choose_text(&mut self, unit: &mut Unit, text: &str) {
        self.list_choices(unit);
        unit.push(Choice {
            text: text.to_string(),
            candidate: None,
        });
        if let Some(index) = unit.choices.iter().position(|c| c.text == text) {
            unit.selected = index;
        }
    }

    /// 読みを書き換えた文節の候補を作り直して、`text` を選ぶ。0 番目は読みの変換のままなので、
    /// 続けて Space を押せば変換できる。
    fn rechoose(&mut self, unit: &mut Unit, text: &str) {
        unit.choices.clear();
        unit.selected = 0;
        unit.listed = false;
        self.choose_text(unit, text);
    }

    fn clause_response(&mut self, mut clauses: ClauseConversion) -> proto::EditClausesResponse {
        if let Some(unit) = clauses.units.get_mut(clauses.focus) {
            self.list_choices(unit);
        }
        let mut response = clauses.response();
        // 打った文字を、文節の読みの長さで順に切り分ける
        let input = self.composing_text.input();
        let (mut start, mut surface) = (0, 0);
        let count = response.clauses.len();
        for (index, clause) in response.clauses.iter_mut().enumerate() {
            surface += characters(&clause.reading).len();
            let end = if index + 1 == count {
                input.len()
            } else {
                input_boundary(input, surface).max(start)
            };
            let keys = input.get(start..end).map(typed_keys).unwrap_or_default();
            clause.input = if keys.is_empty() {
                clause.reading.clone()
            } else {
                keys
            };
            start = end;
        }
        self.clauses = Some(clauses);
        response
    }

    /// 先頭の文節を学習して取り除く。文節が 1 つのときは何もしない（client が全体を確定する）。
    fn commit_first_clause(&mut self, clauses: &mut ClauseConversion) {
        if clauses.units.len() < 2 {
            return;
        }
        let Some(first) = clauses.units.first() else {
            return;
        };
        // 打ち間違いを直した読みで区切ったときは、打った文字と対応しないので確定しない
        if !self
            .composing_text
            .convert_target()
            .starts_with(&first.reading)
        {
            return;
        }
        let length = characters(&first.reading).len();
        if let Some(candidate) = first.chosen().and_then(|choice| choice.candidate.as_ref()) {
            if self.learning_enabled() {
                self.converter.stop_composition();
                self.converter.update_learning_data(candidate);
                self.learning_unsaved = true;
            }
        }
        self.composing_text
            .prefix_complete(&completed_count(&self.composing_text, length));
        self.last_candidates.clear();
        self.correction = None;
        self.corrected_reading = None;
        clauses.units.remove(0);
        clauses.focus = 0;
    }

    /// 入力全体を文節に分ける。読みが空なら None。
    /// `keep_shown`（ライブ変換）では、いま表示している先頭の候補で区切り、表示を変えない。
    fn start_clauses(&mut self, keep_shown: bool) -> Option<ClauseConversion> {
        // 打ち間違いを直した候補を先頭に出しているときは、直した読みで区切る
        let corrected = self
            .corrected_reading
            .clone()
            .filter(|_| self.composing_text.is_at_end_index());
        // カーソルが途中の間は、変換した候補を表示していない
        let shown = ((keep_shown || corrected.is_some()) && self.composing_text.is_at_end_index())
            .then(|| self.last_candidates.first())
            .flatten()
            .map(|(_, _, candidate)| candidate.clone());
        self.composing_text
            .move_cursor_from_cursor_position(isize::MAX);
        let reading = corrected.unwrap_or_else(|| self.composing_text.convert_target().to_string());
        if reading.is_empty() {
            return None;
        }
        let length = characters(&reading).len();
        // 表示は、候補の語のうち読みに収まるものと、残りのかな（`construct_candidate_string`）
        let shown = shown.map(|mut candidate| {
            let mut rest = length;
            let fitting = candidate.data.iter().take_while(|element| {
                let left = rest.checked_sub(characters(&element.ruby).len());
                rest = left.unwrap_or(0);
                left.is_some()
            });
            candidate.data = fitting.cloned().collect();
            candidate
        });
        let complete = shown
            .clone()
            .filter(|candidate| reads_as(candidate, &reading));
        let found = complete.or_else(|| {
            let options = self.options();
            // 予測候補を避けて、読みの全体と一致する候補で区切る
            self.converter
                .request_candidates(&self.composing_text, &options)
                .main_results
                .into_iter()
                .find(|candidate| reads_as(candidate, &reading))
        });
        let reading = characters(&reading);
        let mut units = self.divide_reading(&reading, found.as_ref());
        // 学習の記憶を使わない区切りが表示と違う文字列になるなら、表示している候補で区切る
        if let Some(shown) = shown {
            let kept = divide(&reading, Some(&shown));
            if joined(&units) != joined(&kept) {
                units = kept;
            }
        }
        Some(ClauseConversion { units, focus: 0 })
    }

    /// `reading` 全体を文節に分ける。`learned` は、学習を反映した読み全体の候補。
    /// エンジンは文節をつないだ語も学習して 1 文節にまとめるので、学習の記憶を参照しない区切りの
    /// ほうが文節が多ければ、そちらで分ける。
    fn divide_reading(&mut self, reading: &[Character], learned: Option<&Candidate>) -> Vec<Unit> {
        if !self.learning_enabled() {
            return divide(reading, learned);
        }
        let whole: String = reading.iter().map(Character::as_str).collect();
        let plain = self.convert_without_learning(&whole);
        let count = |candidate: Option<&Candidate>| {
            candidate.map_or(1, |candidate| split_clauses(&candidate.data).len())
        };
        if count(learned) >= count(plain.as_ref()) {
            return divide(reading, learned);
        }
        let mut units = divide(reading, plain.as_ref());
        // 全体の文字列が同じなら、どの文節にも学習で変わるところは無い
        if learned.map(|candidate| &candidate.text) != plain.as_ref().map(|c| &c.text) {
            let options = self.options();
            for unit in &mut units {
                let found = self
                    .convert_apart(&unit.reading, &options)
                    .into_iter()
                    .find(|candidate| reads_as(candidate, &unit.reading));
                if let Some(candidate) = found {
                    unit.choices = vec![Choice {
                        text: candidate.text.clone(),
                        candidate: Some(candidate),
                    }];
                }
            }
        }
        units
    }

    /// 学習の記憶を参照せずに `reading` を変換し、読み全体と一致する最初の候補を返す。
    /// 記憶を参照しない設定に切り替えても、まだ保存していない学習は消えない。
    fn convert_without_learning(&mut self, reading: &str) -> Option<Candidate> {
        let original = self.options();
        let mut options = original.clone();
        options.learning_type = LearningType::Nothing;
        let candidates = self.convert_apart(reading, &options);
        // 変換を挟まずに学習の保存や登録が来ても効くように、すぐ元に戻す
        self.converter.update_learning_config(LearningConfig {
            learning_type: original.learning_type,
            max_memory_count: original.max_memory_count,
            memory_url: Some(original.memory_directory_url),
        });
        candidates
            .into_iter()
            .find(|candidate| reads_as(candidate, reading))
    }

    /// 注目文節を `offset` 字伸び縮みさせて、後ろの読みは区切り直す。
    fn resize_clause(&mut self, clauses: &mut ClauseConversion, offset: isize) {
        let focus = clauses.focus;
        let Some(rest) = clauses.units.get(focus..) else {
            return;
        };
        let Some(current) = rest.first().map(|unit| characters(&unit.reading).len()) else {
            return;
        };
        let rest = characters(
            &rest
                .iter()
                .map(|unit| unit.reading.as_str())
                .collect::<String>(),
        );
        let length = current.saturating_add_signed(offset).max(1).min(rest.len());
        let Some((head, tail)) = rest.split_at_checked(length) else {
            return;
        };
        // これ以上伸び縮みできないときは、選んだ候補を保つ
        if length == current {
            return;
        }

        let join = |part: &[Character]| part.iter().map(Character::as_str).collect::<String>();
        let mut units = vec![Unit::new(join(head), None)];
        if !tail.is_empty() {
            let reading = join(tail);
            let options = self.options();
            let candidates = self.convert_apart(&reading, &options);
            let found = candidates
                .iter()
                .find(|candidate| reads_as(candidate, &reading));
            units.extend(self.divide_reading(tail, found));
        }
        clauses.units.truncate(focus);
        clauses.units.extend(units);
    }

    /// 文節の候補を並べる。区切ったときの文字列、変換した候補、ひらがな、カタカナの順。
    fn list_choices(&mut self, unit: &mut Unit) {
        if unit.listed {
            return;
        }
        let mut options = self.options();
        options.zenzai_mode = ZenzaiMode::off();
        options.require_japanese_prediction = PredictionMode::Disabled;
        options.n_best = CLAUSE_CANDIDATE_COUNT;
        for candidate in self.convert_apart(&unit.reading, &options) {
            if reads_as(&candidate, &unit.reading) {
                unit.push(Choice {
                    text: candidate.text.clone(),
                    candidate: Some(candidate),
                });
            }
        }
        for text in [unit.reading.clone(), unit.reading.to_katakana()] {
            unit.push(Choice {
                text,
                candidate: None,
            });
        }
        unit.listed = true;
    }

    /// 読み `reading` を、入力中の変換とは別のセッションで変換する。
    /// 同じセッションを使うと、入力中の変換の差分キャッシュが壊れる。
    fn convert_apart(&mut self, reading: &str, options: &ConvertRequestOptions) -> Vec<Candidate> {
        let mut composing_text = ComposingText::default();
        composing_text.insert_str_at_cursor_position(reading, &InputStyle::Direct);
        let session = self.converter.create_session();
        let result = self.converter.with_session(&session, |converter| {
            converter
                .request_candidates(&composing_text, options)
                .main_results
        });
        self.converter.remove_session(&session);
        result.unwrap_or_default()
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
        self.clauses = None;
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

    /// カーソルより左の文章のうち最後の段落と、右の文章のうち最初の段落を文脈にする。
    pub fn set_context(&mut self, context: &str, right_context: &str) {
        self.right_context = right_context
            .split(['\r', '\n'])
            .next()
            .unwrap_or_default()
            .to_string();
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
        self.correction = None;
        // 切り替わる前の文脈は、別の文書のものかもしれないので使わない
        if self.uses_context() != used_context {
            self.context.clear();
            self.right_context.clear();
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
                    right_side_context: Some(self.right_context.clone())
                        .filter(|context| !context.is_empty()),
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
        let hiragana = self.composing_text.convert_target().to_string();
        let input = typed_keys(&self.composing_text.input());
        // カーソルが途中の間は、変換しない（候補はカーソルより後を扱えない）
        self.corrected_reading = None;
        if !self.composing_text.is_at_end_index() {
            self.last_candidates.clear();
            let cursor = self.composing_text.convert_target_cursor_position();
            let after_cursor = characters(&hiragana)
                .get(usize::try_from(cursor).unwrap_or(0)..)
                .map(|rest| rest.iter().map(Character::as_str).collect())
                .unwrap_or_default();
            return proto::ComposingText {
                hiragana,
                suggestions: Vec::new(),
                after_cursor,
                input,
            };
        }

        let options = self.options();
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

        if self.settings.typo_correction {
            self.add_correction(&input, &hiragana, &mut suggestions);
        }

        proto::ComposingText {
            hiragana,
            suggestions,
            after_cursor: String::new(),
            input,
        }
    }

    /// 打ち間違いを直した候補を足す。打ったとおりの候補にアルファベットが残るときは先頭に、
    /// そうでなければ 2 番目に置く。打ったとおりの候補はそのまま残る。
    fn add_correction(
        &mut self,
        keys: &str,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        if self
            .correction
            .as_ref()
            .is_none_or(|(seen, _)| seen != keys)
        {
            let found = self.correct(keys, reading);
            self.correction = Some((keys.to_string(), found));
        }
        let Some(correction) = self
            .correction
            .as_ref()
            .and_then(|(_, found)| found.clone())
        else {
            return;
        };
        if suggestions.iter().any(|s| s.text == correction.text) {
            return;
        }
        let first = suggestions.first().is_none_or(|s| {
            let shown = format!("{}{}", s.text, s.subtext);
            typo::body(&shown).chars().any(|c| c.is_ascii_lowercase())
        });
        let at = usize::from(!first).min(suggestions.len());
        // 打ちかけのローマ字は、候補に含めず残りとして扱う
        let pending = reading
            .strip_prefix(typo::body(reading))
            .unwrap_or_default();
        let length = self
            .composing_text
            .input()
            .len()
            .saturating_sub(pending.len());
        let wire = i32::try_from(length).unwrap_or(i32::MAX);
        let mut candidate = correction.candidate;
        candidate.composing_count =
            ComposingCount::InputCount(isize::try_from(length).unwrap_or(isize::MAX));
        self.last_candidates.insert(
            at.min(self.last_candidates.len()),
            (correction.text.clone(), wire, candidate),
        );
        suggestions.insert(
            at,
            proto::Suggestion {
                text: correction.text,
                subtext: pending.to_string(),
                corresponding_count: wire,
            },
        );
        if first {
            self.corrected_reading = Some(correction.reading);
        }
    }

    /// 打ち間違いの疑いがあれば、直した読みのうち、いちばん自然に変換できるものを返す。
    fn correct(&mut self, keys: &str, reading: &str) -> Option<Correction> {
        if !typo::is_suspicious(keys, reading) {
            return None;
        }
        // アルファベットが残ると分かる打鍵まで
        let stuck = (1..=keys.len()).find(|&end| {
            keys.get(..end)
                .is_some_and(|head| typo::is_suspicious(head, &kana(head)))
        })?;
        let pending = reading
            .strip_prefix(typo::body(reading))
            .unwrap_or_default();
        let mut readings: Vec<String> = Vec::new();
        for variant in typo::variants(keys, stuck) {
            let mut kana = kana(&variant);
            // 打ち終わりの「n」は「ん」（「すみませn」）
            if pending.is_empty() && kana.ends_with('n') {
                kana.pop();
                kana.push('ん');
            }
            let fixed = typo::body(&kana);
            if kana.strip_prefix(fixed) == Some(pending)
                && !fixed.is_empty()
                && !fixed.chars().any(|c| c.is_ascii_alphabetic())
                && !readings.contains(&kana)
            {
                readings.push(kana);
                if readings.len() == CORRECTION_LIMIT {
                    break;
                }
            }
        }

        let mut options = self.options();
        options.require_japanese_prediction = PredictionMode::Disabled;
        options.n_best = 1;
        let mut plain = options.clone();
        plain.zenzai_mode = ZenzaiMode::off();
        let mut best: Option<(String, Candidate)> = None;
        for kana in readings {
            // 打ちかけのアルファベットは含めずに変換する
            let Some(candidate) = self.convert_whole(typo::body(&kana), &plain) else {
                continue;
            };
            if best
                .as_ref()
                .is_none_or(|(_, other)| candidate.value > other.value)
            {
                best = Some((kana, candidate));
            }
        }
        // 辞書の点数が読みの長さに比べて低いものは、直せていないとみなす（英単語など）
        let (kana, mut candidate) = best.filter(|(kana, candidate)| {
            let length = u16::try_from(characters(typo::body(kana)).len()).unwrap_or(u16::MAX);
            candidate.value >= MINIMUM_VALUE_PER_CHARACTER * f32::from(length)
        })?;
        // 表示する文字列は、ほかの候補と同じ設定（Zenzai）で変換する
        let fixed = typo::body(&kana);
        if self.uses_context() {
            candidate = self.convert_whole(fixed, &options).unwrap_or(candidate);
        }
        Some(Correction {
            text: construct_candidate_string(&candidate, fixed),
            reading: kana,
            candidate,
        })
    }

    /// `reading` を別のセッションで変換し、全体を読む候補を返す。
    fn convert_whole(
        &mut self,
        reading: &str,
        options: &ConvertRequestOptions,
    ) -> Option<Candidate> {
        self.convert_apart(reading, options)
            .into_iter()
            .find(|candidate| reads_as(candidate, reading))
    }
}
/// `index` 番目の文節の読みが、変換対象の何字目で終わるか。
fn reading_end(clauses: &ClauseConversion, index: usize) -> usize {
    clauses
        .units
        .iter()
        .take(index + 1)
        .map(|unit| characters(&unit.reading).len())
        .sum()
}

/// 文節の読みをつないだもの。
fn readings(clauses: &ClauseConversion) -> String {
    clauses
        .units
        .iter()
        .map(|unit| unit.reading.as_str())
        .collect()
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

/// 読みの先頭 `surface` 文字を打った入力の数。末尾の単独の n のように、後の打鍵で
/// かなが決まる文字は、前の文節の分に入れる。
fn input_boundary(input: &[InputElement], surface: usize) -> usize {
    (0..=input.len())
        .rev()
        .find(|&end| {
            let target = ComposingText::get_convert_target(input.iter().take(end));
            characters(&target).len() <= surface
        })
        .unwrap_or(0)
}

/// 読みの先頭 `surface` 文字を取り除く指定。打鍵の切れ目で分けられるときは打鍵の数で指定し、
/// 残りの打鍵（F9・F10 の英字になる）を残す。
fn completed_count(composing_text: &ComposingText, surface: usize) -> ComposingCount {
    let input = composing_text.input();
    let end = input_boundary(input, surface);
    let rest = ComposingText::get_convert_target(input.iter().skip(end));
    let expected: String = characters(composing_text.convert_target())
        .iter()
        .skip(surface)
        .map(ToString::to_string)
        .collect();
    if rest == expected {
        ComposingCount::InputCount(isize::try_from(end).unwrap_or(isize::MAX))
    } else {
        ComposingCount::SurfaceCount(isize::try_from(surface).unwrap_or(isize::MAX))
    }
}

#[cfg(test)]
mod boundary_tests {
    use super::*;

    #[test]
    fn keeps_typed_keys_across_a_single_n() {
        for (keys, first, rest) in [("honwo", "hon", "wo"), ("honnwo", "honn", "wo")] {
            let mut composing_text = ComposingText::default();
            composing_text.insert_str_at_cursor_position(keys, &InputStyle::Roman2Kana);
            let end = input_boundary(composing_text.input(), 2);
            assert_eq!(typed_keys(&composing_text.input()[..end]), first);
            composing_text.prefix_complete(&completed_count(&composing_text, 2));
            assert_eq!(composing_text.convert_target(), "を");
            assert_eq!(typed_keys(composing_text.input()), rest);
        }
    }
}
