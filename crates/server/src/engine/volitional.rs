use kana_kanji_converter::dictionary_management::entry::DicdataElementMetadata;

use super::{proto, Engine};

const PARTICLES: [char; 2] = ['に', 'と'];
const ENDINGS: [&str; 9] = ["", "か", "かな", "ね", "よ", "。", "！", "？", "か？"];
const BEFORE_CARRYING: [char; 5] = ['を', 'が', 'は', 'も', 'で'];
const NOUNS: [&str; 4] = ["使用", "仕様", "試用", "私用"];

impl Engine {
    pub(super) fn left_text(&self) -> &str {
        self.left
            .last()
            .map_or(&self.context, |element| element.word.as_str())
    }

    pub(super) fn prefer_volitional(
        &mut self,
        reading: &str,
        suggestions: &mut [proto::Suggestion],
    ) {
        let Some((before, ending)) = reading.rsplit_once("しよう") else {
            return;
        };
        let left = if before.is_empty() {
            self.left_text()
        } else {
            before
        };
        if !ENDINGS.contains(&ending) || !left.ends_with(PARTICLES) {
            return;
        }
        let Some(first) = suggestions.first() else {
            return;
        };
        let Some((noun, (stem, _))) = NOUNS
            .iter()
            .find_map(|noun| Some((noun, first.text.rsplit_once(noun)?)))
        else {
            return;
        };
        if stem.ends_with(PARTICLES) && self.learned_phrase(&format!("{}{noun}", last_char(stem))) {
            return;
        }
        let wanted = format!("{stem}しよう{ending}");
        let Some(index) = suggestions.iter().position(|s| s.text == wanted) else {
            return;
        };
        if let Some(front) = suggestions.get_mut(..=index) {
            front.rotate_right(1);
        }
        if let Some(front) = self.last_candidates.get_mut(..=index) {
            front.rotate_right(1);
        }
        self.reordered = true;
    }

    pub(super) fn prefer_becoming(
        &mut self,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        if self.has_model()
            || !reading.starts_with("になっ")
            || self.left_text().ends_with(BEFORE_CARRYING)
        {
            return;
        }
        let (Some(first), Some((text, wire, candidate))) =
            (suggestions.first(), self.last_candidates.first())
        else {
            return;
        };
        let Some(rest) = text.strip_prefix("担っ") else {
            return;
        };
        let wanted = format!("になっ{rest}");
        let mut candidate = candidate.clone();
        let Some(word) = candidate.data.first_mut() else {
            return;
        };
        let Some(ending) = word.word.strip_prefix("担っ") else {
            return;
        };
        word.word = format!("になっ{ending}");
        candidate.text = format!(
            "になっ{}",
            candidate.text.strip_prefix("担っ").unwrap_or(rest)
        );
        let suggestion = proto::Suggestion {
            text: wanted.clone(),
            learned: false,
            ..first.clone()
        };
        let entry = (wanted.clone(), *wire, candidate);
        if let Some(index) = suggestions.iter().position(|s| s.text == wanted) {
            suggestions.remove(index);
            if index < self.last_candidates.len() {
                self.last_candidates.remove(index);
            }
        }
        suggestions.insert(0, suggestion);
        self.last_candidates.insert(0, entry);
        self.reordered = true;
    }
}

impl Engine {
    fn learned_phrase(&self, phrase: &str) -> bool {
        self.last_candidates
            .first()
            .is_some_and(|(_, _, candidate)| {
                candidate.data.iter().any(|element| {
                    element
                        .metadata
                        .contains(DicdataElementMetadata::IS_LEARNED)
                        && element.word.contains(phrase)
                })
            })
    }
}

fn last_char(text: &str) -> &str {
    text.char_indices()
        .next_back()
        .and_then(|(at, _)| text.get(at..))
        .unwrap_or_default()
}
