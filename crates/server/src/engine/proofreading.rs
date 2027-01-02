use super::*;

struct Standard<'a>(&'a mut KanaKanjiConverter);

impl proofread::Dictionary for Standard<'_> {
    fn words(&mut self, ruby: &str) -> Vec<DicdataElement> {
        self.0.standard_words(ruby)
    }

    fn neighbor(&self, left: &DicdataElement, right: &DicdataElement) -> f32 {
        self.0.neighbor_value(left, right)
    }
}

fn kana_words(
    first: &Candidate,
    others: &[(String, i32, Candidate)],
) -> Option<Vec<DicdataElement>> {
    let [only] = first.data.as_slice() else {
        return None;
    };
    if only.word != proofread::kana(&only.ruby) {
        return None;
    }
    let words = &others
        .iter()
        .map(|(_, _, candidate)| &candidate.data)
        .find(|data| {
            data.len() > 1
                && data
                    .iter()
                    .map(|word| word.ruby.as_str())
                    .collect::<String>()
                    == only.ruby
        })?;
    Some(
        words
            .iter()
            .map(|word| DicdataElement {
                word: proofread::kana(&word.ruby),
                ..word.clone()
            })
            .collect(),
    )
}

impl Engine {
    pub(super) fn add_proofreading(&mut self, suggestions: &mut Vec<proto::Suggestion>) {
        let (Some(first), Some((_, wire, candidate))) =
            (suggestions.first(), self.last_candidates.first())
        else {
            return;
        };
        let data = self
            .last_candidates
            .get(1..)
            .and_then(|others| kana_words(candidate, others))
            .unwrap_or_else(|| candidate.data.clone());
        let Some(fix) = proofread::fix(&first.text, &data, &mut Standard(&mut self.converter))
            .filter(|fix| self.settings.charset.allows(&fix.text))
        else {
            return;
        };
        let note = fix.kind.label().to_string();
        let existing = suggestions
            .iter()
            .position(|s| s.text == fix.text)
            .filter(|&at| at < self.last_candidates.len());
        let (mut suggestion, last) = match existing {
            Some(at) => (suggestions.remove(at), self.last_candidates.remove(at)),
            None => {
                let mut unlearned = candidate.clone();
                unlearned.data.clear();
                let suggestion = proto::Suggestion {
                    text: fix.text.clone(),
                    subtext: first.subtext.clone(),
                    corresponding_count: first.corresponding_count,
                    learned: false,
                    reading: String::new(),
                    note: String::new(),
                };
                (suggestion, (fix.text, *wire, unlearned))
            }
        };
        suggestion.note = note;
        suggestions.insert(1, suggestion);
        self.last_candidates.insert(1, last);
    }

    pub(super) fn proofread_clause(&mut self, unit: &mut Unit) {
        let Some(first) = unit.choices.first().filter(|choice| !choice.literal) else {
            return;
        };
        let data = first
            .candidate
            .as_ref()
            .map_or(&[][..], |candidate| candidate.data.as_slice());
        if let Some(fix) = proofread::fix(&first.text, data, &mut Standard(&mut self.converter))
            .filter(|fix| self.settings.charset.allows(&fix.text))
        {
            unit.insert_note(Choice {
                text: fix.text,
                candidate: None,
                literal: false,
                note: fix.kind.label(),
            });
        }
    }
}
