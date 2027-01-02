use super::learning::NotForgotten;
use std::collections::HashSet;

use super::*;
use crate::clauses::learned;

const LIMIT: usize = 5;
const HISTORY_LIMIT: usize = 3;
const DICTIONARY_LIMIT: usize = 16;

pub(super) struct Prediction {
    pub(super) text: String,
    pub(super) reading: String,
    pub(super) candidate: Candidate,
    pub(super) history: bool,
}

impl Engine {
    pub(super) fn with_predictions(
        &mut self,
        mut response: proto::ComposingText,
    ) -> proto::ComposingText {
        let typed = self.composing_text.convert_target().to_string();
        let Some(live) = response.suggestions.first().map(|s| s.text.clone()) else {
            return response;
        };
        if !self.client_predictions
            || !self.settings.prediction
            || !self.composing_text.is_at_end_index()
            || !has_kana(&typed)
        {
            return response;
        }

        let length = self.composing_text.input().len();
        let count = ComposingCount::InputCount(isize::try_from(length).unwrap_or(isize::MAX));
        let mut found = Vec::new();
        if self.learning_enabled() {
            let threshold = self.settings.learning_threshold;
            let whole = typed
                .strip_suffix('n')
                .map_or_else(|| typed.clone(), |head| format!("{head}ん"));
            let shown = &response.suggestions;
            let history = self
                .history
                .matches(&typed, threshold, HISTORY_LIMIT + shown.len())
                .into_iter()
                .filter(|(reading, text)| {
                    *reading != whole || shown.iter().all(|s| s.text != *text)
                })
                .take(HISTORY_LIMIT);
            for (reading, text) in history {
                let candidate = Candidate::new(
                    text,
                    0.0,
                    count.clone(),
                    MIDData::Bos.mid(),
                    Vec::new(),
                    true,
                    true,
                );
                found.push((candidate, Some(reading)));
            }
        }
        let options = self.sentence_options();
        found.extend(
            self.converter
                .request_word_predictions(&self.composing_text, &options, DICTIONARY_LIMIT)
                .into_iter()
                .map(|candidate| (candidate, None)),
        );

        let mut seen = HashSet::from([live]);
        let mut suggestions = Vec::new();
        for (candidate, history) in found {
            if suggestions.len() >= LIMIT {
                break;
            }
            if self.usable(vec![candidate.clone()]).is_empty()
                || !seen.insert(candidate.text.clone())
            {
                continue;
            }
            let from_history = history.is_some();
            let reading = history.unwrap_or_else(|| {
                candidate
                    .data
                    .iter()
                    .map(|element| element.ruby.to_hiragana())
                    .collect()
            });
            suggestions.push(proto::Suggestion {
                text: candidate.text.clone(),
                subtext: String::new(),
                corresponding_count: i32::try_from(length).unwrap_or(i32::MAX),
                learned: from_history || learned(&candidate),
                reading: reading.clone(),
                note: String::new(),
            });
            self.predictions.push(Prediction {
                text: candidate.text.clone(),
                reading,
                candidate,
                history: from_history,
            });
        }
        response.prediction_count = i32::try_from(suggestions.len()).unwrap_or(0);
        suggestions.append(&mut response.suggestions);
        response.suggestions = suggestions;
        response
    }

    pub fn warm_prediction(&mut self, reading: &str) {
        if !self.settings.prediction {
            return;
        }
        let mut composing_text = ComposingText::default();
        composing_text.insert_str_at_cursor_position(reading, &InputStyle::Direct);
        let options = self.sentence_options();
        let _ = self
            .converter
            .request_word_predictions(&composing_text, &options, 1);
    }

    pub(super) fn forget_history(
        &mut self,
        reading: &str,
        text: &str,
    ) -> Result<bool, NotForgotten> {
        let word = digits::half(text);
        let katakana = digits::half(&reading.to_katakana());
        let sentence = Candidate::new(
            word.clone(),
            0.0,
            ComposingCount::InputCount(0),
            MIDData::Bos.mid(),
            vec![DicdataElement::new(
                word.clone(),
                katakana.clone(),
                0,
                0,
                0,
                0.0,
                0.0,
                DicdataElementMetadata::EMPTY,
            )],
            false,
            false,
        );
        let result = self.converter.forget_memory_of_reading(&sentence);
        let done = self.memory_rewritten(result);
        self.stop_composition();
        self.correction = None;
        self.selections.forget(&katakana, &word);
        if !done {
            return Err(NotForgotten);
        }
        let chosen = self.choices.forget(reading, &word);
        self.unmark(&sentence.data);
        for prediction in &mut self.predictions {
            prediction.history &= prediction.reading != reading || prediction.text != text;
        }
        Ok(self.history.remove(reading, text) || chosen)
    }
}
