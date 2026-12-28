//! 学習・忘却・保存。

use super::*;

/// 1 回の「忘れる」で、同じ表記の別の区切りを探し直す回数の上限。
const FORGET_LIMIT: usize = 4;

/// 覚えた語を忘れようとしたが、長期記憶を書き直せなかった。
#[derive(Clone, Copy, Debug)]
pub struct NotForgotten;

impl Engine {
    pub(super) fn learning_directory(&self) -> Option<PathBuf> {
        self.data_directory()
            .map(|directory| directory.join("learning"))
    }

    pub(super) fn learning_enabled(&self) -> bool {
        self.settings.learning
            && (self.settings_loaded || !self.settings_unread)
            && self.learning_directory().is_some()
    }

    /// 直前に返した候補のうち、確定した文字列のものを学習して、(予測なら予測の読み, その単語) を返す。
    /// 見つからなければ None。
    /// `index` は、確定した候補の位置。同じ文字列の候補が複数あっても、選んだものを学習する。
    pub(super) fn learn(
        &mut self,
        committed_text: &str,
        offset: Option<i32>,
        index: i32,
    ) -> Option<(Option<String>, Vec<DicdataElement>)> {
        if committed_text.is_empty() {
            return None;
        }
        let index = usize::try_from(index).ok();
        let prediction = |index: usize| {
            self.predictions
                .get(index)
                .filter(|prediction| prediction.text == committed_text)
        };
        // 一覧の先頭は予測で、その後ろが `last_candidates`
        let chosen = index
            .and_then(|index| index.checked_sub(self.predictions.len()))
            .and_then(|index| self.last_candidates.get(index))
            .filter(|(text, _, _)| text == committed_text);
        let listed = chosen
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
            .map(|(_, _, candidate)| (None, candidate.clone()));
        let found = index
            .and_then(prediction)
            .map(|p| (Some(p.reading.clone()), p.candidate.clone()))
            .or(listed)
            .or_else(|| {
                self.predictions
                    .iter()
                    .find(|p| p.text == committed_text)
                    .map(|p| (Some(p.reading.clone()), p.candidate.clone()))
            })
            // 数字を半角にする設定（`candidates.number_width`）では、全角で打った数字を含む読みをそのまま
            // 確定すると、確定した文字列は全角で、候補は半角になる。数字の幅を除いて照合する
            .or_else(|| {
                let committed = digits::half(committed_text);
                self.last_candidates
                    .iter()
                    .find(|(text, _, _)| digits::half(text) == committed)
                    .map(|(_, _, candidate)| (None, candidate.clone()))
            })
            .or_else(|| {
                let committed = digits::half(committed_text);
                self.predictions
                    .iter()
                    .find(|p| digits::half(&p.text) == committed)
                    .map(|p| (Some(p.reading.clone()), p.candidate.clone()))
            });
        let (reading, candidate) = found?;
        self.memorize(&candidate, &mut Vec::new());
        Some((reading, candidate.data))
    }

    /// 確定した語を覚える。回数は語（読みと表記）ごとに数え、覚える回数に届いた語だけを覚える。
    /// `counted` は今回の確定で数えた語。同じ語が何度出ても、1 回と数える。
    pub(super) fn memorize(
        &mut self,
        candidate: &Candidate,
        counted: &mut Vec<(String, String, bool)>,
    ) {
        // 打った読みに収まる語が無い候補（予測）と、覚えない入力
        if candidate.data.is_empty() || !self.records_learning() {
            return;
        }
        let threshold = self.settings.learning_threshold;
        let mut reached = Vec::with_capacity(candidate.data.len());
        for element in &candidate.data {
            let (ruby, word) = (element.ruby.as_str(), element.word.as_str());
            let known = counted.iter().find(|(r, w, _)| r == ruby && w == word);
            let result = match known {
                Some(&(_, _, result)) => result,
                None => {
                    let result = self.selections.reaches(ruby, word, threshold);
                    counted.push((ruby.to_string(), word.to_string(), result));
                    result
                }
            };
            reached.push(result);
        }
        if reached.iter().all(|&reached| reached) {
            self.converter.update_learning_data(candidate);
            self.learning_unsaved = true;
            return;
        }
        let mut run = Vec::new();
        for (element, reached) in candidate.data.iter().zip(reached) {
            if reached {
                run.push(element.clone());
                continue;
            }
            self.memorize_part(candidate, std::mem::take(&mut run));
            // 覚えない語の前後を、つなげて覚えないようにする
            self.stop_composition();
        }
        self.memorize_part(candidate, run);
    }

    /// 候補のうち、続いている語 `data` だけを覚える。
    pub(super) fn memorize_part(&mut self, candidate: &Candidate, data: Vec<DicdataElement>) {
        if data.is_empty() {
            return;
        }
        let mut part = candidate.clone();
        part.data = data;
        self.converter.update_learning_data(&part);
        self.learning_unsaved = true;
    }

    /// いま出している候補一覧の `index` 番目（文字列が `text`）の、学習で覚えた語を忘れる。
    /// 一覧が変わっていた・覚えた語を含まないときは false。
    ///
    /// # Errors
    /// 長期記憶を書き直せなかったとき。一覧の印は残るので、もう一度忘れられる。
    pub fn forget_candidate(&mut self, index: i32, text: &str) -> Result<bool, NotForgotten> {
        let Ok(index) = usize::try_from(index) else {
            return Ok(false);
        };
        // 通常の候補を忘れるときは、同じ表記の入力の履歴も忘れる
        let mut removed = false;
        let candidate = match &self.clauses {
            Some(clauses) => {
                let widths = Widths::of(self.composing_text.input(), self.settings.half_numbers);
                let shown = clauses.response(&widths).candidates;
                (shown.get(index).map(String::as_str) == Some(text))
                    .then(|| clauses.units.get(clauses.focus))
                    .flatten()
                    .and_then(|unit| unit.choices.get(index))
                    .and_then(|choice| choice.candidate.clone())
            }
            // 一覧の先頭は予測で、その後ろが `last_candidates`
            None => match index.checked_sub(self.predictions.len()) {
                Some(index) => {
                    let found = self
                        .last_candidates
                        .get(index)
                        .filter(|(shown, _, _)| shown == text)
                        .map(|(_, _, candidate)| candidate.clone());
                    removed = found.is_some() && self.history.remove_text(text);
                    found
                }
                None => match self.predictions.get(index).filter(|p| p.text == text) {
                    Some(p) if p.history => {
                        let reading = p.reading.clone();
                        return self.forget_history(&reading, text);
                    }
                    found => found.map(|p| p.candidate.clone()),
                },
            },
        };
        let Some(mut candidate) = candidate else {
            return Ok(removed);
        };
        removed |= self.choices.forget_word(&digits::half(text));
        let (word, ruby) = candidate
            .data
            .iter()
            .fold((String::new(), String::new()), |(word, ruby), element| {
                (word + &element.word, ruby + &element.ruby)
            });
        // 覚えた語だけを忘れる（「今日は」の「は」のような、覚えていない語は残す）
        candidate.data.retain(|element| {
            element
                .metadata
                .contains(DicdataElementMetadata::IS_LEARNED)
        });
        if candidate.data.is_empty() {
            return Ok(removed);
        }
        // エンジンは語をつないだもの（「紙を」）も覚えるので、候補全体をつないだ語も忘れる
        let mut forgotten = candidate.clone();
        forgotten.data.push(DicdataElement::new(
            word.clone(),
            ruby.clone(),
            0,
            0,
            0,
            0.0,
            0.0,
            DicdataElementMetadata::EMPTY,
        ));
        let mut done = self.forget_memory(&forgotten);
        // 前の変換の途中結果は覚えた語の評価を持ったままなので、使い回させない
        self.stop_composition();
        self.correction = None;
        // 同じ表記を別の区切り（「紙を」に対する「紙」＋「を」）でも覚えていれば、それも忘れる
        let reading = ruby.to_hiragana();
        let mut options = self.options();
        options.require_japanese_prediction = PredictionMode::Disabled;
        options.zenzai_mode = ZenzaiMode::off();
        for _ in 0..FORGET_LIMIT {
            let mut rest: Vec<DicdataElement> = self
                .convert_apart(&reading, &options)
                .into_iter()
                .filter(|other| other.text == word)
                .flat_map(|other| other.data)
                .filter(|element| {
                    element
                        .metadata
                        .contains(DicdataElementMetadata::IS_LEARNED)
                })
                .collect();
            if rest.is_empty() {
                break;
            }
            let mut other = candidate.clone();
            other.data.clone_from(&rest);
            done &= self.forget_memory(&other);
            candidate.data.append(&mut rest);
        }
        for element in &candidate.data {
            self.selections.forget(&element.ruby, &element.word);
        }
        if !done {
            return Err(NotForgotten);
        }
        // 一覧の印も外す（同じ一覧のまま、もう一度忘れようとしても何もしない）
        let forget = |data: &mut Vec<DicdataElement>| {
            for element in data.iter_mut().filter(|element| {
                candidate.data.iter().any(|forgotten| {
                    forgotten.ruby == element.ruby && forgotten.word == element.word
                })
            }) {
                element.metadata = DicdataElementMetadata::EMPTY;
            }
        };
        for (_, _, last) in &mut self.last_candidates {
            forget(&mut last.data);
        }
        for prediction in &mut self.predictions {
            forget(&mut prediction.candidate.data);
        }
        if let Some(clauses) = &mut self.clauses {
            for unit in &mut clauses.units {
                for choice in &mut unit.choices {
                    if let Some(chosen) = &mut choice.candidate {
                        forget(&mut chosen.data);
                    }
                }
            }
        }
        Ok(true)
    }

    /// 一覧の先頭が読み全体の変換で、利用者が別の候補 `committed_text` を確定したとき、先頭を退けたとみなす。
    /// `predicted` は予測を選んだときの読み。忘れた語があれば true。
    pub(super) fn forget_rejected_list(
        &mut self,
        reading: &str,
        predicted: Option<&str>,
        committed_text: &str,
        index: i32,
    ) -> bool {
        if self.commits_unconverted(committed_text, index)
            || predicted.is_some_and(|predicted| correction_records::reads_on(reading, predicted))
        {
            return false;
        }
        let first = self
            .last_candidates
            .first()
            .map(|(_, _, candidate)| candidate.clone())
            .filter(|candidate| reads_as(candidate, reading));
        first.is_some_and(|first| self.forget_rejected(&first, committed_text))
    }

    /// 先頭に出した変換 `first` を利用者が `committed` に直して確定したとき、`first` に使った、誤って
    /// 覚えた句を忘れる。エンジンは確定した語をつないだもの（「で内容にしてください」）も覚えるので、一度
    /// 誤変換のまま確定すると、正しい表記を覚えた後も同じ点で残り、直しても先頭に戻る。
    /// 忘れるのは、標準の辞書にもユーザー辞書にも無く、漢字とひらがなが混ざるものだけ。漢字の部分だけが違うもの
    /// （「伊藤さん」と「伊東さん」）は、文脈で使い分けるので残す。忘れた語があれば true。
    pub(super) fn forget_rejected(&mut self, first: &Candidate, committed: &str) -> bool {
        if !self.records_learning() {
            return false;
        }
        let committed = without_kanji(&digits::half(committed));
        let mut rejected = first.clone();
        rejected.data.retain(|element| {
            element
                .metadata
                .contains(DicdataElementMetadata::IS_LEARNED)
                && element.word.chars().any(is_kanji)
                && element.word.chars().any(|c| matches!(c, 'ぁ'..='ゖ'))
                && !committed.contains(&without_kanji(&digits::half(&element.word)))
                && self
                    .converter
                    .standard_words(&element.ruby)
                    .iter()
                    .chain(&self.converter.user_words(&element.ruby))
                    .all(|word| word.word != element.word)
        });
        if rejected.data.is_empty() {
            return false;
        }
        // 書き直せなければログに残る。確定はやめない
        let result = self.converter.forget_memory_of_reading(&rejected);
        let forgotten = self.memory_rewritten(result);
        if forgotten {
            for element in &rejected.data {
                self.selections.forget(&element.ruby, &element.word);
            }
        }
        forgotten
    }

    /// エンジンの記憶から忘れる。長期記憶を書き直せなければ、ログに残して false を返す。
    pub(super) fn forget_memory(&mut self, candidate: &Candidate) -> bool {
        let result = self.converter.forget_memory(candidate);
        self.memory_rewritten(result)
    }

    /// 忘れた後の始末をする。`result` が失敗なら、ログに残して false を返す。
    fn memory_rewritten(&mut self, result: Result<(), LearningMemoryError>) -> bool {
        // 打ち間違いの補正が覚えた変換と判断は、忘れる前の学習の点を持っている
        self.scored_readings.clear();
        self.typo_searched.clear();
        match result {
            Ok(()) => {
                self.remove_stale_learning_files();
                true
            }
            Err(error) => {
                shared::log_error!("Failed to forget the learned words: {error}");
                // 書き直しが途中で止まっていれば、次の保存で続きから直す
                self.learning_unsaved = true;
                false
            }
        }
    }

    /// 忘却や保存で使わなくなった学習のファイルを消す（ADR-052）。失敗しても保存した内容は変わらない。
    fn remove_stale_learning_files(&mut self) {
        if let Err(error) = self.converter.remove_stale_learning_files() {
            shared::log_error!(
                "Failed to remove the stale learning files: {:?}",
                error.kind()
            );
        }
    }

    /// 各文節の選んだ候補を、前から順に学習する。
    pub(super) fn learn_clauses(&mut self, clauses: &ClauseConversion) {
        if !self.learning_enabled() {
            return;
        }
        let mut counted = Vec::new();
        for candidate in clauses
            .units
            .iter()
            .filter_map(|unit| unit.chosen()?.candidate.as_ref())
        {
            // 前の文節を覚えたままだと、エンジンは 2 つの文節をつないだ語も学習し、
            // 次の文節変換で 1 文節にまとまってしまうので、文節ごとに切り離す
            self.stop_composition();
            self.memorize(candidate, &mut counted);
        }
    }

    /// 学習の保存を予約する必要があるか。true を返したら、呼び出し側が後で `save_learning` を呼ぶ。
    pub fn request_save(&mut self) -> bool {
        let unsaved = self.learning_unsaved
            || self.selections.unsaved()
            || self.choices.unsaved()
            || self.history.unsaved()
            || self.corrections.unsaved();
        let request = unsaved && !self.save_requested;
        self.save_requested |= request;
        request
    }

    /// まだ書いていない学習をファイルに保存する。学習データ全体を書き直すので、確定のたびには行わない。
    pub fn save_learning(&mut self) {
        self.save_requested = false;
        if std::mem::take(&mut self.learning_unsaved) {
            if let Err(error) = self.converter.commit_update_learning_data() {
                shared::log_error!("Failed to save the learning data: {error}");
                // 次の予約で書き直す
                self.learning_unsaved = true;
            } else {
                self.remove_stale_learning_files();
            }
        }
        self.selections.save();
        self.choices.save();
        self.history.save();
        self.corrections.save();
    }

    /// 設定ファイルの場所（テストでは None）。
    pub fn settings_file(&self) -> Option<PathBuf> {
        self.paths.settings_file.clone()
    }

    /// 学習した入力履歴と、訂正の記録を消す。
    ///
    /// # Errors
    /// 消せないファイルがあるとき。
    pub fn reset_learning(&mut self) -> std::io::Result<()> {
        // 履歴は学習のフォルダーと別の場所にある。片方が失敗しても、残りは消す
        let history = self.history.clear();
        let history = history.and(self.corrections.clear());
        self.unit = Pending::default();
        let Some(directory) = self.learning_directory() else {
            return history;
        };
        // まだ一度も変換していないと、エンジンは記憶の場所を知らない
        self.converter.update_learning_config(LearningConfig {
            learning_type: LearningType::InputAndOutput,
            max_memory_count: MAX_MEMORY_COUNT,
            memory_url: Some(directory),
        });
        // 片方が失敗しても、もう片方は消す
        let memory = self.converter.reset_memory();
        let selections = self.selections.clear().and(self.choices.clear());
        self.learning_unsaved = false;
        self.stop_composition();
        let reset = memory.and(selections).and(history);
        if let Err(error) = &reset {
            shared::log_error!("Failed to reset the learning data: {error}");
        }
        reset
    }
}

/// 続く漢字を 1 つの印に置き換える。かなの並びだけを比べるため。
fn without_kanji(text: &str) -> String {
    let mut shape = String::with_capacity(text.len());
    for c in text.chars() {
        if !is_kanji(c) && c != '々' {
            shape.push(c);
        } else if !shape.ends_with('\0') {
            shape.push('\0');
        }
    }
    shape
}
