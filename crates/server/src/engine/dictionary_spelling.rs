use kana_kanji_converter::converter_api::candidate::Candidate;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};

use super::*;

impl Engine {
    pub(super) fn lead_with_a_dictionary_word(
        &mut self,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        if !self.has_model() || !self.context.is_empty() || suggestions.is_empty() {
            return;
        }
        let Some(dictionary) = self.dictionary_top.clone() else {
            return;
        };
        let body = typo::body(reading);
        if dictionary.data.len() != 1 || !reads_as(&dictionary, body) {
            return;
        }
        if body == reading {
            let wire = i32::try_from(self.composing_text.input().len()).unwrap_or(i32::MAX);
            self.lead_with(dictionary, 0, wire, reading, suggestions);
            return;
        }
        let Some((at, wire, mut candidate)) = self
            .last_candidates
            .iter()
            .enumerate()
            .find(|(_, (_, _, candidate))| reads_as(candidate, reading))
            .map(|(at, (_, wire, candidate))| (at, *wire, candidate.clone()))
        else {
            return;
        };
        let mut ruby = String::new();
        let Some(words) = candidate.data.iter().position(|element| {
            ruby.push_str(&element.ruby);
            ruby.to_hiragana() == body
        }) else {
            return;
        };
        candidate.data.splice(..=words, dictionary.data);
        candidate.text = candidate.data.iter().map(|e| e.word.as_str()).collect();
        self.lead_with(candidate, at, wire, reading, suggestions);
    }

    fn lead_with(
        &mut self,
        candidate: Candidate,
        at: usize,
        wire: i32,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        let text = construct_candidate_string(&candidate, &characters(reading));
        if let Some(index) = suggestions
            .iter()
            .position(|s| s.text == text && s.subtext.is_empty())
        {
            if index <= at {
                return;
            }
            suggestions.remove(index);
            self.last_candidates.remove(index);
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
        self.reordered = true;
    }

    pub(super) fn prefer_dictionary_spelling(
        &mut self,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        if !self.has_model() || suggestions.is_empty() {
            return;
        }
        let Some((_, wire, top)) = self.last_candidates.first() else {
            return;
        };
        let (wire, top) = (*wire, top.clone());
        if !reads_as(&top, reading) {
            return;
        }
        let Some(candidate) = self.in_dictionary_spelling(&top) else {
            return;
        };
        self.lead_with(candidate, 0, wire, reading, suggestions);
    }

    pub(super) fn in_dictionary_spelling(&mut self, candidate: &Candidate) -> Option<Candidate> {
        let dictionary = self.dictionary_top.clone()?;
        let mut replacement = candidate.clone();
        let mut replaced = false;
        let mut start = String::new();
        let strays = digits::strays(self.word_before(), &candidate.data, None);
        for (element, stray) in replacement.data.iter_mut().zip(strays) {
            let ruby = element.ruby.clone();
            if stray {
                let kana = ruby.to_hiragana();
                if let Some(word) = word_at(&dictionary, &start, &ruby, &kana) {
                    *element = word.clone();
                    replaced = true;
                }
            } else if is_english(element) {
                if let Some(word) = word_at(&dictionary, &start, &ruby, &ruby)
                    .filter(|_| self.ranks_katakana_first(element))
                {
                    *element = word.clone();
                    replaced = true;
                }
            }
            start.push_str(&ruby);
        }
        if !replaced {
            return None;
        }
        replacement.text = replacement.data.iter().map(|e| e.word.as_str()).collect();
        Some(replacement)
    }

    fn ranks_katakana_first(&mut self, element: &DicdataElement) -> bool {
        let words = self.converter.standard_words(&element.ruby);
        let best = |spelling: &str| {
            words
                .iter()
                .filter(|word| word.word.eq_ignore_ascii_case(spelling))
                .map(DicdataElement::value)
                .max_by(f32::total_cmp)
        };
        matches!(
            (best(&element.ruby), best(&element.word)),
            (Some(katakana), Some(english)) if katakana > english
        )
    }
}

fn is_english(element: &DicdataElement) -> bool {
    element.word.starts_with(|c: char| c.is_ascii_alphabetic())
        && element.word.is_ascii()
        && !element.ruby.is_ascii()
        && !element
            .metadata
            .contains(DicdataElementMetadata::IS_LEARNED)
        && !element
            .metadata
            .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY)
}

fn word_at<'a>(
    candidate: &'a Candidate,
    start: &str,
    ruby: &str,
    spelling: &str,
) -> Option<&'a DicdataElement> {
    let mut before = String::new();
    candidate.data.iter().find(|element| {
        let found = before == start && element.ruby == ruby && element.word == spelling;
        before.push_str(&element.ruby);
        found
    })
}
