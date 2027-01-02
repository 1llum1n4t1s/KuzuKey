use kana_kanji_converter::converter_api::Candidate;
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use kana_kanji_converter::input_management::composing_text::ComposingCount;
use shared::proto;
use swift_utils::string_utils::StringUtils;
use swift_utils::{character_count, Character};

use crate::corrections::Kind;
use crate::digits::{self, Widths};

pub(crate) fn learned(candidate: &Candidate) -> bool {
    candidate.data.iter().any(|element| {
        element
            .metadata
            .contains(DicdataElementMetadata::IS_LEARNED)
    })
}

pub(crate) struct Choice {
    pub text: String,
    pub candidate: Option<Candidate>,
    pub literal: bool,
    pub note: &'static str,
}

pub(crate) struct Unit {
    pub reading: String,
    pub choices: Vec<Choice>,
    pub selected: usize,
    pub listed: bool,
    pub decided: bool,
}

impl Choice {
    fn shown(&self, widths: &Widths, skip: usize) -> String {
        match &self.candidate {
            _ if self.literal => self.text.clone(),
            Some(candidate) => widths.apply_candidate(&self.text, &candidate.data, skip),
            None => widths.apply(&self.text, skip),
        }
    }
}

impl Unit {
    pub fn new(reading: String, first: Option<Choice>) -> Self {
        Self {
            reading,
            choices: first.into_iter().collect(),
            selected: 0,
            listed: false,
            decided: false,
        }
    }

    pub fn push(&mut self, choice: Choice) {
        if self
            .choices
            .iter()
            .all(|other| other.text != choice.text || other.literal != choice.literal)
        {
            self.choices.push(choice);
        }
    }

    pub fn insert_note(&mut self, mut choice: Choice) {
        if self.choices.is_empty() {
            return;
        }
        let chosen = self.selected;
        let existing = self
            .choices
            .iter()
            .position(|other| other.text == choice.text && !other.literal);
        if existing == Some(0) {
            return;
        }
        if let Some(at) = existing {
            let note = choice.note;
            choice = self.choices.remove(at);
            choice.note = note;
            if chosen == at {
                self.selected = 1;
            } else if (1..at).contains(&chosen) {
                self.selected = chosen + 1;
            }
        } else if chosen >= 1 {
            self.selected = chosen + 1;
        }
        self.choices.insert(1, choice);
    }

    pub fn chosen(&self) -> Option<&Choice> {
        self.choices.get(self.selected)
    }

    pub fn is_candidate(&self) -> bool {
        self.chosen()
            .is_some_and(|choice| choice.candidate.is_some())
    }

    pub fn words(&self) -> Vec<DicdataElement> {
        self.chosen()
            .and_then(|choice| choice.candidate.as_ref())
            .map_or_else(Vec::new, |candidate| candidate.data.clone())
    }

    pub fn settle_widths(&mut self, widths: &Widths, skip: usize) {
        if !widths.any_wide() {
            return;
        }
        let selected = std::mem::take(&mut self.selected);
        for (index, mut choice) in std::mem::take(&mut self.choices).into_iter().enumerate() {
            choice.text = choice.shown(widths, skip);
            choice.literal = true;
            let position = self
                .choices
                .iter()
                .position(|other| other.text == choice.text)
                .unwrap_or_else(|| {
                    self.choices.push(choice);
                    self.choices.len() - 1
                });
            if index == selected {
                self.selected = position;
            }
        }
        let others: Vec<Choice> = self
            .choices
            .iter()
            .filter_map(|choice| {
                Some(Choice {
                    text: digits::other_width(&choice.text)?,
                    candidate: choice.candidate.clone(),
                    literal: true,
                    note: "",
                })
            })
            .collect();
        for other in others {
            self.push(other);
        }
    }
}

pub(crate) struct ClauseConversion {
    pub units: Vec<Unit>,
    pub focus: usize,
    pub origin: Option<Origin>,
}

pub(crate) struct Origin {
    pub kind: Kind,
    pub candidate: Option<Candidate>,
    pub reading: String,
    pub text: String,
    pub committed_reading: String,
    pub committed_text: String,
    pub dated: bool,
    pub before: String,
    pub after: String,
}

impl ClauseConversion {
    pub fn words(&self) -> Vec<DicdataElement> {
        self.units.iter().flat_map(Unit::words).collect()
    }

    pub fn text(&self, widths: &Widths) -> String {
        self.response(widths)
            .clauses
            .into_iter()
            .map(|clause| clause.text)
            .collect()
    }

    pub fn response(&self, widths: &Widths) -> proto::EditClausesResponse {
        let focused = self.units.get(self.focus);
        let skips: Vec<usize> = self
            .units
            .iter()
            .scan(0, |total, unit| {
                let skip = *total;
                *total += digits::count(&unit.reading);
                Some(skip)
            })
            .collect();
        let focused_skip = skips.get(self.focus).copied().unwrap_or_default();
        proto::EditClausesResponse {
            clauses: self
                .units
                .iter()
                .zip(&skips)
                .map(|(unit, &skip)| proto::Clause {
                    reading: widths.apply(&unit.reading, skip),
                    text: unit
                        .chosen()
                        .map(|choice| choice.shown(widths, skip))
                        .unwrap_or_default(),
                    input: String::new(),
                    decided: unit.decided,
                })
                .collect(),
            focus: i32::try_from(self.focus).unwrap_or(i32::MAX),
            candidates: focused
                .into_iter()
                .flat_map(|unit| &unit.choices)
                .map(|choice| choice.shown(widths, focused_skip))
                .collect(),
            selection: focused
                .map(|unit| i32::try_from(unit.selected).unwrap_or(i32::MAX))
                .unwrap_or_default(),
            composing_text: None,
            learned: focused
                .into_iter()
                .flat_map(|unit| &unit.choices)
                .map(|choice| choice.candidate.as_ref().is_some_and(learned))
                .collect(),
            notes: focused
                .into_iter()
                .flat_map(|unit| &unit.choices)
                .map(|choice| choice.note.to_string())
                .collect(),
            committed: 0,
        }
    }
}

pub(crate) fn reads_as(candidate: &Candidate, reading: &str) -> bool {
    let ruby: String = candidate
        .data
        .iter()
        .map(|element| element.ruby.as_str())
        .collect();
    ruby == reading.to_katakana()
}

pub(crate) fn joined(units: &[Unit]) -> String {
    units
        .iter()
        .filter_map(Unit::chosen)
        .map(|choice| choice.text.as_str())
        .collect()
}

pub fn split_clauses(data: &[DicdataElement]) -> Vec<(usize, String, Vec<DicdataElement>)> {
    let mut clauses: Vec<(usize, String, Vec<DicdataElement>)> = Vec::new();
    let mut last_rcid = None;
    for element in data {
        let length = character_count(&element.ruby);
        let starts_clause = !element.word.is_empty()
            && last_rcid.is_some_and(|rcid| DicdataStore::is_clause(rcid, element.lcid));
        match clauses.last_mut() {
            Some((total, word, elements)) if !starts_clause => {
                *total += length;
                word.push_str(&element.word);
                elements.push(element.clone());
            }
            _ => clauses.push((length, element.word.clone(), vec![element.clone()])),
        }
        last_rcid = Some(element.rcid);
    }
    clauses
}

pub(crate) fn divide(reading: &[Character], candidate: Option<&Candidate>) -> Vec<Unit> {
    if reading.is_empty() {
        return Vec::new();
    }
    let kana = |part: &[Character]| -> Unit {
        let text: String = part.iter().map(Character::as_str).collect();
        let choice = Choice {
            text: text.clone(),
            candidate: None,
            literal: false,
            note: "",
        };
        Unit::new(text, Some(choice))
    };
    let Some(candidate) = candidate else {
        return vec![kana(reading)];
    };

    let pieces = split_clauses(&candidate.data);
    if pieces.iter().map(|(length, _, _)| length).sum::<usize>() > reading.len() {
        let mut unit = kana(reading);
        unit.choices = vec![Choice {
            text: candidate.text.clone(),
            candidate: Some(candidate.clone()),
            literal: false,
            note: "",
        }];
        return vec![unit];
    }

    let mut rest = reading;
    let mut units = Vec::new();
    for (length, word, data) in pieces {
        let Some((part, after)) = rest.split_at_checked(length) else {
            break;
        };
        rest = after;
        let text = Candidate::parse_template_text(&word);
        let last_mid = data.last().map_or(501, |element| element.mid);
        let learned = Candidate::new(
            text.clone(),
            0.0,
            ComposingCount::SurfaceCount(isize::try_from(length).unwrap_or(isize::MAX)),
            last_mid,
            data,
            true,
            candidate.is_learning_target,
        );
        units.push(Unit::new(
            part.iter().map(Character::as_str).collect(),
            Some(Choice {
                text,
                candidate: Some(learned),
                literal: false,
                note: "",
            }),
        ));
    }
    if !rest.is_empty() {
        units.push(kana(rest));
    }
    units
}

#[cfg(test)]
mod tests {
    use kana_kanji_converter::dictionary_management::entry::{CIDData, DicdataElementMetadata};
    use swift_utils::characters;

    use super::*;

    fn element(word: &str, ruby: &str, cid: i64) -> DicdataElement {
        DicdataElement::new(
            word,
            ruby,
            cid,
            cid,
            0,
            0.0,
            0.0,
            DicdataElementMetadata::EMPTY,
        )
    }

    fn noun(word: &str, ruby: &str) -> DicdataElement {
        element(word, ruby, CIDData::固有名詞.cid())
    }

    fn particle(word: &str, ruby: &str) -> DicdataElement {
        element(word, ruby, 261)
    }

    fn summary(data: &[DicdataElement]) -> Vec<(usize, String, usize)> {
        split_clauses(data)
            .into_iter()
            .map(|(length, word, elements)| (length, word, elements.len()))
            .collect()
    }

    fn candidate(data: Vec<DicdataElement>) -> Candidate {
        let text: String = data.iter().map(|element| element.word.as_str()).collect();
        Candidate::simple(text, 0.0, ComposingCount::InputCount(0), 0, data)
    }

    fn texts(reading: &str, candidate: Option<&Candidate>) -> Vec<(String, String)> {
        divide(&characters(reading), candidate)
            .iter()
            .map(|unit| {
                (
                    unit.reading.clone(),
                    unit.chosen()
                        .map(|choice| choice.text.clone())
                        .unwrap_or_default(),
                )
            })
            .collect()
    }

    fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
            .collect()
    }

    fn unit(texts: &[&str], selected: usize) -> Unit {
        let mut unit = Unit::new(String::new(), None);
        unit.choices = texts.iter().map(|text| choice(text, "")).collect();
        unit.selected = selected;
        unit
    }

    fn choice(text: &str, note: &'static str) -> Choice {
        Choice {
            text: text.to_string(),
            candidate: None,
            literal: false,
            note,
        }
    }

    fn noted(unit: &Unit) -> Vec<(&str, &str)> {
        unit.choices
            .iter()
            .map(|choice| (choice.text.as_str(), choice.note))
            .collect()
    }

    #[test]
    fn inserts_a_noted_choice_second_and_keeps_the_selection() {
        for (selected, expected) in [(0, 0), (1, 2), (2, 3)] {
            let mut unit = unit(&["見れる", "みれる", "ミレル"], selected);
            unit.insert_note(choice("見られる", "ら抜き"));
            assert_eq!(
                noted(&unit),
                [
                    ("見れる", ""),
                    ("見られる", "ら抜き"),
                    ("みれる", ""),
                    ("ミレル", "")
                ]
            );
            assert_eq!(unit.selected, expected);
        }
        for (selected, expected) in [(0, 0), (1, 2), (2, 1), (3, 3)] {
            let mut unit = unit(&["見れる", "みれる", "見られる", "ミレル"], selected);
            unit.insert_note(choice("見られる", "ら抜き"));
            assert_eq!(
                noted(&unit),
                [
                    ("見れる", ""),
                    ("見られる", "ら抜き"),
                    ("みれる", ""),
                    ("ミレル", "")
                ]
            );
            assert_eq!(unit.selected, expected);
        }
        let mut same = unit(&["見られる"], 0);
        same.insert_note(choice("見られる", "ら抜き"));
        assert_eq!(noted(&same), [("見られる", "")]);
        let mut empty = unit(&[], 0);
        empty.insert_note(choice("見られる", "ら抜き"));
        assert!(empty.choices.is_empty());
    }

    #[test]
    fn keeps_an_empty_word_in_the_previous_clause() {
        let data = [
            noun("今日", "キョウ"),
            noun("", "ハ"),
            noun("天気", "テンキ"),
        ];
        assert_eq!(
            summary(&data),
            [(4, "今日".to_string(), 2), (3, "天気".to_string(), 1)]
        );
        assert!(split_clauses(&[]).is_empty());
    }

    #[test]
    fn counts_grapheme_clusters() {
        assert_eq!(
            summary(&[noun("蛾", "か\u{3099}")]),
            [(1, "蛾".to_string(), 1)]
        );
    }

    #[test]
    fn divides_the_reading_at_the_clause_boundaries() {
        let candidate = candidate(vec![
            noun("今日", "キョウ"),
            particle("は", "ハ"),
            noun("天気", "テンキ"),
        ]);
        assert_eq!(
            texts("きょうはてんき", Some(&candidate)),
            pairs(&[("きょうは", "今日は"), ("てんき", "天気")])
        );
        assert_eq!(
            texts("きょうはてんきn", Some(&candidate)),
            pairs(&[("きょうは", "今日は"), ("てんき", "天気"), ("n", "n")])
        );
        assert_eq!(
            texts("きょうは", Some(&candidate)),
            pairs(&[("きょうは", "今日は天気")])
        );
        assert_eq!(texts("きょう", None), pairs(&[("きょう", "きょう")]));
        assert!(texts("", Some(&candidate)).is_empty());
    }
}
