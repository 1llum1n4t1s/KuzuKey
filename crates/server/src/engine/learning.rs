use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::entry::CIDData;

use super::*;

const FORGET_LIMIT: usize = 4;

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
        let before = self.word_before();
        self.memorize(&candidate, before, None, &mut Vec::new());
        Some((reading, candidate.data))
    }

    pub(super) fn memorize(
        &mut self,
        candidate: &Candidate,
        before: Option<i64>,
        after: Option<&DicdataElement>,
        counted: &mut Vec<(String, String, bool)>,
    ) {
        if candidate.data.is_empty() || !self.records_learning() {
            return;
        }
        let threshold = self.settings.learning_threshold;
        let mut reached = Vec::with_capacity(candidate.data.len());
        let strays = digits::strays(before, &candidate.data, after);
        for (element, stray) in candidate.data.iter().zip(strays) {
            if stray {
                reached.push(false);
                continue;
            }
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
            self.stop_composition();
        }
        self.memorize_part(candidate, run);
    }

    pub(super) fn memorize_part(&mut self, candidate: &Candidate, data: Vec<DicdataElement>) {
        if data.is_empty() {
            return;
        }
        let mut part = candidate.clone();
        part.data = data;
        self.converter.update_learning_data(&part);
        self.learning_unsaved = true;
    }

    pub fn forget_candidate(&mut self, index: i32, text: &str) -> Result<bool, NotForgotten> {
        let result = self.forget_listed(index, text);
        if matches!(result, Ok(true)) {
            self.forgotten.push(digits::half(text));
        }
        result
    }

    pub(super) fn was_forgotten(&self, text: &str) -> bool {
        !self.forgotten.is_empty() && self.forgotten.contains(&digits::half(text))
    }

    pub(super) fn was_forgotten_within(&self, text: &str) -> bool {
        let text = digits::half(text);
        self.forgotten
            .iter()
            .any(|forgotten| forgotten.contains(&text))
    }

    fn forget_listed(&mut self, index: i32, text: &str) -> Result<bool, NotForgotten> {
        let marks = self.learned_marks(index, text);
        let Ok(index) = usize::try_from(index) else {
            return Ok(false);
        };
        if marks.get(index) != Some(&true) {
            return Ok(false);
        }
        let mut removed = false;
        let candidate = match &self.clauses {
            Some(clauses) => {
                let widths = Widths::of(self.composing_text.input(), self.settings.half_numbers);
                let shown = clauses.response(&widths).candidates;
                let listed = shown.get(index).map(String::as_str) == Some(text);
                let found = listed
                    .then(|| clauses.units.get(clauses.focus))
                    .flatten()
                    .and_then(|unit| unit.choices.get(index))
                    .and_then(|choice| choice.candidate.clone());
                if listed {
                    removed = self.forget_shown_history(text);
                    removed |= self.choices.forget_word(&digits::half(text));
                }
                found
            }
            None => match index.checked_sub(self.predictions.len()) {
                Some(index) => {
                    let found = self
                        .last_candidates
                        .get(index)
                        .filter(|(shown, _, _)| shown == text)
                        .map(|(_, _, candidate)| candidate.clone());
                    removed = found.is_some() && self.forget_shown_history(text);
                    found
                }
                None => match self.predictions.get(index).filter(|p| p.text == text) {
                    Some(p) if p.history => {
                        let reading = p.reading.clone();
                        return self.forget_history(&reading, text);
                    }
                    found => {
                        let found = found.map(|p| p.candidate.clone());
                        removed = found.is_some() && self.forget_shown_history(text);
                        found
                    }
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
        candidate.data.retain(|element| {
            element
                .metadata
                .contains(DicdataElementMetadata::IS_LEARNED)
        });
        if candidate.data.is_empty() {
            return Ok(removed);
        }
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
        self.stop_composition();
        self.correction = None;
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
        self.unmark(&candidate.data);
        Ok(true)
    }

    fn forget_shown_history(&mut self, text: &str) -> bool {
        let mut removed = false;
        for text in [digits::half(text), digits::wide(text), text.to_string()] {
            removed |= self.history.remove_text(&text);
        }
        for prediction in &mut self.predictions {
            prediction.history &= digits::half(&prediction.text) != digits::half(text);
        }
        removed
    }

    pub fn learned_marks(&mut self, index: i32, text: &str) -> Vec<bool> {
        let marks: Vec<(String, bool)> =
            if let Some(clauses) = &self.clauses {
                let widths = Widths::of(self.composing_text.input(), self.settings.half_numbers);
                let mut shown = clauses.response(&widths);
                mark_chosen(
                    clauses,
                    &mut self.choices,
                    self.settings.learning_threshold,
                    &mut shown,
                );
                shown.candidates.into_iter().zip(shown.learned).collect()
            } else {
                let chosen = self.choices.get(
                    &dates::finished(self.composing_text.convert_target()),
                    self.settings.learning_threshold,
                );
                self.predictions
                    .iter()
                    .map(|p| (p.text.clone(), p.history || learned(&p.candidate)))
                    .chain(self.last_candidates.iter().enumerate().map(
                        |(at, (text, _, candidate))| {
                            let chosen =
                                at == 0 && chosen.as_deref() == Some(digits::half(text).as_str());
                            (text.clone(), chosen || learned(candidate))
                        },
                    ))
                    .collect()
            };
        let same = usize::try_from(index)
            .ok()
            .and_then(|index| marks.get(index))
            .is_some_and(|(shown, _)| shown == text);
        if same {
            marks.into_iter().map(|(_, learned)| learned).collect()
        } else {
            Vec::new()
        }
    }

    pub fn remove_forgotten(&mut self, index: i32, text: &str) -> Option<(Vec<bool>, i32)> {
        let mut marks = self.learned_marks(index, text);
        let index = usize::try_from(index).ok()?;
        if index >= marks.len() {
            return None;
        }
        let mut removed = 1;
        if let Some(mut clauses) = self.clauses.take() {
            removed = self.remove_forgotten_choice(&mut clauses, index, text);
            self.clauses = Some(clauses);
            if removed == 0 {
                return None;
            }
        } else {
            let listed = index.checked_sub(self.predictions.len());
            if listed.is_some() && self.last_candidates.len() < 2 || self.comes_back(listed, text) {
                return None;
            }
            match listed {
                None => {
                    self.predictions.remove(index);
                }
                Some(at) => {
                    self.last_candidates.remove(at);
                    if at == 0 {
                        let fix = self
                            .last_candidates
                            .first()
                            .filter(|(_, _, candidate)| candidate.data.is_empty())
                            .map(|(text, _, _)| text.clone())
                            .filter(|_| self.last_candidates.len() > 1);
                        if fix.is_some_and(|fix| !self.comes_back(Some(0), &fix)) {
                            self.last_candidates.remove(0);
                            removed = 2;
                        }
                        self.corrected_reading = self.leading_correction();
                        self.reordered = false;
                        self.converted_first = None;
                    }
                }
            }
        }
        marks.drain(index..index + removed);
        Some((marks, i32::try_from(removed).unwrap_or(i32::MAX)))
    }

    fn leading_correction(&self) -> Option<String> {
        let (text, _, candidate) = self.last_candidates.first()?;
        let (_, found) = self.correction.as_ref()?;
        found
            .as_ref()
            .filter(|found| found.text == *text && reads_as(candidate, &found.reading))
            .map(|found| found.reading.clone())
    }

    fn comes_back(&mut self, listed: Option<usize>, text: &str) -> bool {
        let response = self.converted_again();
        let count = match listed {
            Some(_) => response.suggestions.len(),
            None => usize::try_from(response.prediction_count).unwrap_or(0),
        };
        let word = digits::half(text);
        response
            .suggestions
            .iter()
            .take(count)
            .any(|suggestion| digits::half(&suggestion.text) == word)
    }

    fn converted_again(&mut self) -> proto::ComposingText {
        let last_candidates = std::mem::take(&mut self.last_candidates);
        let predictions = std::mem::take(&mut self.predictions);
        let corrected_reading = self.corrected_reading.take();
        let converted_first = self.converted_first.take();
        let reordered = self.reordered;

        let response = self.convert();
        let response = self.with_predictions(response);

        self.last_candidates = last_candidates;
        self.predictions = predictions;
        self.corrected_reading = corrected_reading;
        self.converted_first = converted_first;
        self.reordered = reordered;
        response
    }

    fn remove_forgotten_choice(
        &mut self,
        clauses: &mut ClauseConversion,
        index: usize,
        text: &str,
    ) -> usize {
        let Some(unit) = clauses.units.get_mut(clauses.focus) else {
            return 0;
        };
        if unit.choices.len() < 2 || index >= unit.choices.len() {
            return 0;
        }
        let word = digits::half(text);
        let mut fresh = Unit::new(unit.reading.clone(), None);
        self.list_choices(&mut fresh);
        if fresh
            .choices
            .iter()
            .any(|choice| digits::half(&choice.text) == word)
        {
            return 0;
        }
        if index == 0
            && self
                .converted_again()
                .suggestions
                .iter()
                .any(|suggestion| digits::half(&suggestion.text).contains(&word))
        {
            return 0;
        }
        let fixed = index == 0
            && unit.choices.len() > 2
            && unit.choices.get(1).is_some_and(|fix| {
                !fix.note.is_empty() && fresh.choices.iter().all(|choice| choice.text != fix.text)
            });
        let removed = 1 + usize::from(fixed);
        unit.choices.drain(index..index + removed);
        if unit.selected >= index + removed {
            unit.selected -= removed;
        } else {
            unit.selected = unit.selected.min(index);
        }
        unit.selected = unit.selected.min(unit.choices.len() - 1);
        removed
    }

    pub(super) fn unmark(&mut self, words: &[DicdataElement]) {
        let forget = |data: &mut Vec<DicdataElement>| {
            for element in data.iter_mut().filter(|element| {
                words.iter().any(|forgotten| {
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
    }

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

    pub(super) fn forget_rejected(&mut self, first: &Candidate, committed: &str) -> bool {
        if !self.learning_enabled() || self.private_input {
            return false;
        }
        let shown = digits::half(committed);
        let committed = without_kanji(&shown);
        let respelled = |element: &DicdataElement| {
            DicdataStore::number_as_kana(element).is_some_and(|word| shown.contains(&word))
        };
        let mut rejected = first.clone();
        rejected.data.retain(|element| {
            element
                .metadata
                .contains(DicdataElementMetadata::IS_LEARNED)
                && (element.word.chars().any(is_kanji)
                    && element.word.chars().any(|c| matches!(c, 'ぁ'..='ゖ'))
                    || DicdataStore::has_stray_number(element)
                    || respelled(element))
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
        let result = self.converter.forget_memory_of_reading(&rejected);
        let forgotten = self.memory_rewritten(result);
        if forgotten {
            for element in &rejected.data {
                self.selections.forget(&element.ruby, &element.word);
            }
        }
        forgotten
    }

    pub(super) fn forget_memory(&mut self, candidate: &Candidate) -> bool {
        let result = self.converter.forget_memory(candidate);
        self.memory_rewritten(result)
    }

    pub(super) fn memory_rewritten(&mut self, result: Result<(), LearningMemoryError>) -> bool {
        self.scored_readings.clear();
        self.typo_searched.clear();
        match result {
            Ok(()) => {
                self.remove_stale_learning_files();
                true
            }
            Err(error) => {
                shared::log_error!("Failed to forget the learned words: {error}");
                self.learning_unsaved = true;
                false
            }
        }
    }

    fn remove_stale_learning_files(&mut self) {
        if let Err(error) = self.converter.remove_stale_learning_files() {
            shared::log_error!(
                "Failed to remove the stale learning files: {:?}",
                error.kind()
            );
        }
    }

    pub(super) fn learn_clauses(&mut self, clauses: &ClauseConversion) {
        if !self.learning_enabled() {
            return;
        }
        let mut counted = Vec::new();
        let mut before = self.word_before();
        let commits_forgotten = self.commits_forgotten;
        for (index, unit) in clauses.units.iter().enumerate() {
            let Some(candidate) = unit.chosen().and_then(|choice| choice.candidate.as_ref()) else {
                before = Some(CIDData::一般名詞.cid());
                continue;
            };
            let after = clauses.units.get(index + 1).map(Unit::words);
            let after = after.as_ref().and_then(|words| words.first());
            self.stop_composition();
            self.commits_forgotten = unit
                .chosen()
                .is_some_and(|choice| self.was_forgotten_within(&choice.text));
            self.memorize(candidate, before, after, &mut counted);
            before = candidate.data.last().map(|word| CIDData::base(word.rcid));
        }
        self.commits_forgotten = commits_forgotten;
    }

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

    pub fn save_learning(&mut self) {
        self.save_requested = false;
        if std::mem::take(&mut self.learning_unsaved) {
            if let Err(error) = self.converter.commit_update_learning_data() {
                shared::log_error!("Failed to save the learning data: {error}");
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

    pub fn settings_file(&self) -> Option<PathBuf> {
        self.paths.settings_file.clone()
    }

    pub fn reset_learning(&mut self) -> std::io::Result<()> {
        let history = self.history.clear();
        let history = history.and(self.corrections.clear());
        self.unit = Pending::default();
        let Some(directory) = self.learning_directory() else {
            return history;
        };
        self.converter.update_learning_config(LearningConfig {
            learning_type: LearningType::InputAndOutput,
            max_memory_count: MAX_MEMORY_COUNT,
            memory_url: Some(directory),
        });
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
