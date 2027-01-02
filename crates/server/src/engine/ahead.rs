use super::*;

pub(super) struct Ahead {
    clause_reading: String,
    alternatives: Option<Vec<Candidate>>,
    clause: Option<Vec<Candidate>>,
}

impl Ahead {
    pub(super) fn for_clause(reading: String) -> Self {
        Self {
            clause_reading: reading,
            alternatives: None,
            clause: None,
        }
    }
}

impl Engine {
    pub(super) fn request_sentences(&mut self, options: &ConvertRequestOptions) -> Vec<Candidate> {
        let Some(mut ahead) = self.ahead.take() else {
            return self
                .converter
                .request_candidates(&self.composing_text, options)
                .main_results;
        };
        let alternatives_options = self.alternatives_options();
        let clause_options = self.clause_options();
        let session = self.alternatives_session();
        let clause_session = self.converter.create_session();
        self.finished_session = Some(clause_session.clone());
        let clause_text = directly_typed(&ahead.clause_reading);
        let composing_text = &self.composing_text;
        let mut meanwhile = |converter: &mut KanaKanjiConverter| {
            converter.search_together(
                (&session, composing_text, &alternatives_options),
                (&clause_session, &clause_text, &clause_options),
            );
            ahead.alternatives = converter
                .with_session(&session, |converter| {
                    converter
                        .request_candidates(composing_text, &alternatives_options)
                        .main_results
                })
                .ok();
            ahead.clause = converter
                .with_session(&clause_session, |converter| {
                    converter
                        .request_candidates(&clause_text, &clause_options)
                        .main_results
                })
                .ok();
        };
        let result = self
            .converter
            .request_candidates_beside(composing_text, options, Some(&mut meanwhile))
            .main_results;
        self.ahead = Some(ahead);
        result
    }

    pub(super) fn take_alternatives_ahead(&mut self) -> Option<Vec<Candidate>> {
        self.ahead.as_mut()?.alternatives.take()
    }

    pub(super) fn take_clause_ahead(&mut self, reading: &str) -> Option<Vec<Candidate>> {
        self.ahead
            .take()
            .filter(|ahead| ahead.clause_reading == reading)?
            .clause
    }
}
