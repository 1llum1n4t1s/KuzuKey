use kana_kanji_converter::converter_api::RequestQuery;

use super::*;

impl Engine {
    pub(super) fn add_alternatives(
        &mut self,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        if suggestions.is_empty() {
            return;
        }
        let body = typo::body(reading);
        if body != reading {
            return;
        }
        let options = self.alternatives_options();
        let limit = options.n_best;
        let found = self.take_alternatives_ahead().or_else(|| {
            let session = self.alternatives_session();
            let composing_text = &self.composing_text;
            self.converter
                .with_session(&session, |converter| {
                    converter
                        .request_candidates(composing_text, &options)
                        .main_results
                })
                .ok()
        });

        self.dictionary_top = found
            .iter()
            .find_map(|found| found.first())
            .filter(|candidate| reads_as(candidate, reading))
            .cloned();

        let mut at = leading_sentences(reading, suggestions).min(self.last_candidates.len());
        let wire = i32::try_from(self.composing_text.input().len()).unwrap_or(i32::MAX);
        let reading_characters = characters(reading);
        for candidate in self
            .usable(found.unwrap_or_default())
            .into_iter()
            .filter(|candidate| reads_as(candidate, reading))
            .take(limit)
        {
            let text = construct_candidate_string(&candidate, &reading_characters);
            if let Some(existing) = suggestions.iter().position(|s| s.text == text) {
                if let Some(last) = self
                    .last_candidates
                    .get_mut(existing)
                    .filter(|(_, _, last)| !reads_as(last, reading))
                {
                    let shown = &mut suggestions[existing];
                    shown.subtext.clear();
                    shown.corresponding_count = wire;
                    shown.learned = learned(&candidate);
                    shown.reading = reading.to_string();
                    *last = (text.clone(), wire, candidate);
                }
                if existing > at && !is_kana(&text, reading) {
                    let suggestion = suggestions.remove(existing);
                    let last = self.last_candidates.remove(existing);
                    suggestions.insert(at, suggestion);
                    self.last_candidates.insert(at, last);
                    at += 1;
                }
                continue;
            }
            suggestions.insert(
                at,
                proto::Suggestion {
                    text: text.clone(),
                    subtext: String::new(),
                    corresponding_count: wire,
                    learned: learned(&candidate),
                    reading: reading.to_string(),
                    note: String::new(),
                },
            );
            self.last_candidates.insert(at, (text, wire, candidate));
            at += 1;
        }
    }

    pub(super) fn alternatives_options(&self) -> ConvertRequestOptions {
        let mut options = self.sentence_options();
        options.require_japanese_prediction = PredictionMode::Disabled;
        options.request_query = RequestQuery::PerfectMatch;
        options.zenzai_mode = ZenzaiMode::off();
        options
    }

    pub(super) fn alternatives_session(&mut self) -> ConversionSessionID {
        let converter = &mut self.converter;
        self.alternatives_session
            .get_or_insert_with(|| converter.create_session())
            .clone()
    }

    pub(super) fn lead_with_a_sentence(
        &mut self,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        let at = suggestions
            .iter()
            .position(|s| s.subtext.is_empty() && !is_kana(&s.text, reading))
            .filter(|&at| at > 0 && at < self.last_candidates.len());
        if let Some(at) = at {
            let suggestion = suggestions.remove(at);
            suggestions.insert(0, suggestion);
            let last = self.last_candidates.remove(at);
            self.last_candidates.insert(0, last);
        }
    }

    pub(super) fn stop_composition(&mut self) {
        self.forget_alternatives();
        self.converter.stop_composition();
    }

    pub(super) fn forget_alternatives(&mut self) {
        let sessions: Vec<ConversionSessionID> = self
            .alternatives_session
            .take()
            .into_iter()
            .chain(self.finished_session.take())
            .collect();
        self.converter.remove_sessions_in_background(&sessions);
    }
}

fn leading_sentences(reading: &str, suggestions: &[proto::Suggestion]) -> usize {
    suggestions
        .iter()
        .enumerate()
        .take_while(|(index, s)| {
            *index == 0 || (s.subtext.is_empty() && !is_kana(&s.text, reading))
        })
        .count()
}
