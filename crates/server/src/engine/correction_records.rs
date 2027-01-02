use super::clause_edit::readings;
use super::*;
use crate::clauses::Origin;

impl Engine {
    fn records_corrections(&self) -> bool {
        self.settings.record_corrections && !self.private_input
    }

    pub(super) fn record_correction(&mut self, correction: &Record) {
        if self.records_corrections() {
            self.corrections.record(correction);
        }
    }

    pub(super) fn mark_origin(
        &self,
        clauses: &mut ClauseConversion,
        kind: Kind,
        candidate: Option<Candidate>,
    ) {
        if !self.records_corrections() && !self.records_learning() {
            return;
        }
        let widths = Widths::of(self.composing_text.input(), self.settings.half_numbers);
        let text = clauses.text(&widths);
        let candidate = candidate.filter(|candidate| {
            let words: String = candidate.data.iter().map(|e| e.word.as_str()).collect();
            digits::half(&words) == digits::half(&text)
        });
        clauses.origin = Some(Origin {
            kind,
            candidate,
            reading: readings(clauses),
            text,
            committed_reading: String::new(),
            committed_text: String::new(),
            dated: false,
            before: self.context.clone(),
            after: self.right_context.clone(),
        });
    }

    pub(super) fn drop_clauses(&mut self) {
        if let Some(mut clauses) = self.clauses.take() {
            self.end_origin(&mut clauses);
        }
    }

    pub(super) fn end_origin(&mut self, clauses: &mut ClauseConversion) {
        let Some(origin) = clauses.origin.take() else {
            return;
        };
        if origin.dated {
            return;
        }
        if digits::half(&origin.committed_text) == digits::half(&origin.committed_reading) {
            return;
        }
        self.record_correction(&Record {
            kind: origin.kind,
            reading: &origin.reading,
            first: &origin.text,
            committed: &origin.committed_text,
            position: None,
            partial: true,
            before: &origin.before,
            after: &origin.after,
        });
    }

    pub(super) fn record_clauses(&mut self, clauses: &ClauseConversion, committed_text: &str) {
        let Some(origin) = &clauses.origin else {
            return;
        };
        self.record_correction(&Record {
            kind: origin.kind,
            reading: &origin.reading,
            first: &origin.text,
            committed: &format!("{}{committed_text}", origin.committed_text),
            position: None,
            partial: false,
            before: &origin.before,
            after: &origin.after,
        });
    }

    fn is_listed(&self, text: &str, index: i32) -> bool {
        let Ok(index) = usize::try_from(index) else {
            return false;
        };
        let shown = match index.checked_sub(self.predictions.len()) {
            Some(index) => self.last_candidates.get(index).map(|(text, _, _)| text),
            None => self.predictions.get(index).map(|p| &p.text),
        };
        shown.is_some_and(|shown| digits::half(shown) == digits::half(text))
    }

    pub(super) fn commits_unconverted(&self, text: &str, index: i32) -> bool {
        !self.settings.live_conversion && !self.is_listed(text, index)
    }

    pub(super) fn record_listed(
        &mut self,
        reading: &str,
        predicted: Option<&str>,
        committed_text: &str,
        index: i32,
        partial: bool,
    ) {
        if self.commits_unconverted(committed_text, index) {
            return;
        }
        if predicted.is_some_and(|predicted| reads_on(reading, predicted)) {
            return;
        }
        let Some(first) = self
            .last_candidates
            .first()
            .map(|(text, _, _)| text.clone())
        else {
            return;
        };
        let position = self
            .last_candidates
            .iter()
            .position(|(text, _, _)| text == committed_text)
            .map(|index| index + 1);
        let (before, after) = (self.context.clone(), self.right_context.clone());
        self.record_correction(&Record {
            kind: Kind::List,
            reading,
            first: &first,
            committed: committed_text,
            position,
            partial,
            before: &before,
            after: &after,
        });
    }
}

pub(super) fn reads_on(reading: &str, predicted: &str) -> bool {
    reading.strip_suffix('n').map_or_else(
        || predicted != reading,
        |head| predicted != format!("{head}ん"),
    )
}
