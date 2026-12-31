//! 選び直した 1 文節の表記を先頭に出すことと、日付の候補を足すこと。

use super::*;
use crate::clauses::split_clauses;

/// 日付の候補を置く位置。「昨日」と「機能」のような、読みの普通の変換を 2 つまで前に残す
pub(super) const DATE_POSITION: usize = 2;

/// 文節が 1 つのとき、選び直して先頭に出している表記の行に、覚えた候補の印を付ける。
/// エンジンの記憶が古くなって消えていても、候補の一覧の Delete で忘れられるようにする。
pub(super) fn mark_chosen(
    clauses: &ClauseConversion,
    choices: &mut Choices,
    threshold: u32,
    response: &mut proto::EditClausesResponse,
) {
    let [unit] = clauses.units.as_slice() else {
        return;
    };
    let Some(word) = choices.get(&dates::finished(&unit.reading), threshold) else {
        return;
    };
    for (text, learned) in response.candidates.iter().zip(&mut response.learned) {
        *learned |= digits::half(text) == word;
    }
}

impl Engine {
    /// 読み全体 `reading` の先頭 `first` を `committed` に選び直した。1 文節なら、次から先頭に出す。
    /// エンジンの学習だけでは、保存した後は Zenzai の選んだ同音語が先頭に戻る。先頭のまま確定したときは
    /// 覚えない（前後の文章で変わる変換を、直前の確定で固定しないため）。助詞などの誤変換かもしれない数
    /// （`digits::has_stray`）では呼ばない。
    pub(super) fn note_choice(
        &mut self,
        reading: &str,
        first: &str,
        committed: &str,
        words: &[DicdataElement],
    ) {
        if !self.records_learning() || words.is_empty() {
            return;
        }
        let reading = dates::finished(reading);
        let ruby: String = words.iter().map(|word| word.ruby.as_str()).collect();
        if ruby != reading.to_katakana() || split_clauses(words).len() != 1 {
            return;
        }
        let (first, committed) = (digits::half(first), digits::half(committed));
        let threshold = self.settings.learning_threshold;
        let led = self.choices.get(&reading, threshold).as_ref() == Some(&first);
        if first == committed {
            if led {
                self.choices.confirm(&reading, &committed);
            }
        } else if led
            && self.converted_first.as_deref().map(digits::half) == Some(committed.clone())
        {
            self.choices.forget_reading(&reading);
        } else {
            self.choices.choose(&reading, &committed, threshold);
        }
    }

    /// 一覧の候補を選んで確定したときの `note_choice`。
    pub(super) fn note_listed_choice(
        &mut self,
        reading: &str,
        committed: &str,
        index: i32,
        words: &[DicdataElement],
    ) {
        if self.commits_unconverted(committed, index) {
            return;
        }
        if let Some((first, _, _)) = self.last_candidates.first() {
            let first = first.clone();
            self.note_choice(reading, &first, committed, words);
        }
    }

    /// 読み全体が `reading` のときに選び直した表記があれば、先頭に出す。
    pub(super) fn lead_with_the_choice(
        &mut self,
        reading: &str,
        widths: &Widths,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        self.converted_first = suggestions.first().map(|s| s.text.clone());
        if !self.learning_enabled() || suggestions.is_empty() {
            return;
        }
        let reading = &dates::finished(reading);
        let Some(word) = self.choices.get(reading, self.settings.learning_threshold) else {
            return;
        };
        let before = self.word_before();
        let usable = |candidate: &Candidate| {
            reads_as(candidate, reading) && !digits::has_stray(before, &candidate.data)
        };
        let found = suggestions
            .iter()
            .zip(&self.last_candidates)
            .position(|(s, (_, _, candidate))| digits::half(&s.text) == word && usable(candidate));
        let (suggestion, last) = if let Some(index) = found {
            (
                suggestions.remove(index),
                self.last_candidates.remove(index),
            )
        } else {
            let Some(candidate) = self
                .clause_candidates(reading)
                .into_iter()
                .find(|candidate| digits::half(&candidate.text) == word && usable(candidate))
            else {
                return;
            };
            let word = widths.apply_candidate(&candidate.text, &candidate.data, 0);
            let wire = i32::try_from(self.composing_text.input().len()).unwrap_or(i32::MAX);
            (
                proto::Suggestion {
                    text: word.clone(),
                    subtext: String::new(),
                    corresponding_count: wire,
                    learned: true,
                    reading: reading.to_string(),
                    note: String::new(),
                },
                (word, wire, candidate),
            )
        };
        suggestions.insert(
            0,
            proto::Suggestion {
                learned: true,
                ..suggestion
            },
        );
        self.last_candidates.insert(0, last);
        self.reordered = true;
        self.corrected_reading = None;
    }

    /// 日付を指す読みなら、日付の候補を足す。語を持たないので、確定しても学習しない。
    pub(super) fn add_dates(&mut self, reading: &str, suggestions: &mut Vec<proto::Suggestion>) {
        let length = self.composing_text.input().len();
        let count = ComposingCount::InputCount(isize::try_from(length).unwrap_or(isize::MAX));
        let wire = i32::try_from(length).unwrap_or(i32::MAX);
        let mut at = DATE_POSITION
            .min(suggestions.len())
            .min(self.last_candidates.len());
        for text in dates::candidates(reading) {
            if suggestions.iter().any(|s| s.text == text) {
                continue;
            }
            let candidate = Candidate::new(
                text.clone(),
                0.0,
                count.clone(),
                MIDData::Bos.mid(),
                Vec::new(),
                true,
                false,
            );
            self.last_candidates
                .insert(at, (text.clone(), wire, candidate));
            suggestions.insert(
                at,
                proto::Suggestion {
                    text,
                    subtext: String::new(),
                    corresponding_count: wire,
                    learned: false,
                    reading: String::new(),
                    note: String::new(),
                },
            );
            at += 1;
        }
    }
}
