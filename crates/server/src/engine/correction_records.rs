//! 訂正の記録（`corrections.jsonl`）に渡す内容。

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

    /// 文節変換を始めたときの表示を覚える。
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
        // 区切り直した表示は `candidate` と違うことがある。見せていない変換を、退けたとみなさない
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

    /// 文節変換をやめる。先に確定した文節があれば、その分だけを比べて残す。
    pub(super) fn drop_clauses(&mut self) {
        if let Some(mut clauses) = self.clauses.take() {
            self.end_origin(&mut clauses);
        }
    }

    /// 読みや文字を直した後の文節は、始めたときの表示と比べない。先に確定した文節だけを比べて残す。
    pub(super) fn end_origin(&mut self, clauses: &mut ClauseConversion) {
        let Some(origin) = clauses.origin.take() else {
            return;
        };
        // 日付にしたのは、変換の訂正ではない
        if origin.dated {
            return;
        }
        // 読みのまま確定した文節は、変換を選んでいない（読みの数字は半角で、確定した文字列は打った幅）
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

    /// 文節変換の全体を `committed_text` で確定した。先に確定した文節も合わせて、始めたときの表示と比べる。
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

    /// 一覧の `index` 番目が `text` か（数字の幅の違いは除く）。
    fn is_listed(&self, text: &str, index: i32) -> bool {
        let Ok(index) = usize::try_from(index) else {
            return false;
        };
        // 一覧の先頭は予測で、その後ろが `last_candidates`
        let shown = match index.checked_sub(self.predictions.len()) {
            Some(index) => self.last_candidates.get(index).map(|(text, _, _)| text),
            None => self.predictions.get(index).map(|p| &p.text),
        };
        shown.is_some_and(|shown| digits::half(shown) == digits::half(text))
    }

    /// 変換せずに確定したか。ライブ変換がオフのときは、変換せずに確定したかなも、先頭の候補の位置で届く
    pub(super) fn commits_unconverted(&self, text: &str, index: i32) -> bool {
        !self.settings.live_conversion && !self.is_listed(text, index)
    }

    /// 一覧の候補 `committed_text` を確定した。`reading` は入力全体の読み、`predicted` は予測を選んだときの読み。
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

/// 読み `predicted` の予測が、打った `reading` の続きまで読むか（訂正ではない）。
/// 打ちかけの「n」は「ん」として比べる
pub(super) fn reads_on(reading: &str, predicted: &str) -> bool {
    reading.strip_suffix('n').map_or_else(
        || predicted != reading,
        |head| predicted != format!("{head}ん"),
    )
}
