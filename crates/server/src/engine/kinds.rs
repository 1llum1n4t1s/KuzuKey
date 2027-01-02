use kana_kanji_converter::converter_api::width_transform::fullwidth_to_halfwidth;

use super::*;

impl Engine {
    pub(super) fn usable(&self, mut candidates: Vec<Candidate>) -> Vec<Candidate> {
        let charset = self.settings.charset;
        candidates.retain(|candidate| {
            let cut = candidate.data.windows(2).any(|pair| {
                pair[0].word.ends_with(|c: char| c.is_ascii_alphabetic())
                    && pair[1].word.starts_with(['ー', 'ン', 'ッ'])
            });
            !cut && charset.allows(&candidate.text)
        });
        candidates
    }

    pub(super) fn is_hidden_kana(&self, text: &str, reading: &str) -> bool {
        let settings = &self.settings;
        if (settings.hiragana && settings.katakana && settings.half_katakana) || !has_kana(reading)
        {
            return false;
        }
        (!self.settings.hiragana && text == reading)
            || (!self.settings.katakana && text == reading.to_katakana())
            || (!self.settings.half_katakana && text == half_katakana(reading))
    }

    pub(super) fn apply_kinds(
        &mut self,
        keys: &str,
        reading: &str,
        shown: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        for index in (1..suggestions.len().min(self.last_candidates.len())).rev() {
            let hidden = suggestions.get(index).is_some_and(|s| {
                self.is_hidden_kana(&s.text, reading) || self.is_hidden_kana(&s.text, shown)
            });
            if hidden {
                suggestions.remove(index);
                self.last_candidates.remove(index);
            }
        }
        if !self.settings.romaji || !has_kana(reading) {
            return;
        }
        let Some((_, _, first)) = self.last_candidates.first() else {
            return;
        };
        let text = romaji(keys);
        if suggestions.iter().any(|s| s.text == text) {
            return;
        }
        let mut candidate = first.clone();
        candidate.data.clear();
        let length = self.composing_text.input().len();
        candidate.composing_count =
            ComposingCount::InputCount(isize::try_from(length).unwrap_or(isize::MAX));
        let wire = i32::try_from(length).unwrap_or(i32::MAX);
        let at = suggestions
            .iter()
            .rposition(|s| is_kana(&s.text, reading) || is_kana(&s.text, shown))
            .map_or(suggestions.len(), |at| at + 1)
            .min(self.last_candidates.len());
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
    }
}

pub(super) fn is_kana(text: &str, reading: &str) -> bool {
    text == reading || text == reading.to_katakana() || text == half_katakana(reading)
}

pub(super) fn has_kana(reading: &str) -> bool {
    reading.to_hiragana() != reading.to_katakana()
}

pub(super) fn half_katakana(reading: &str) -> String {
    fullwidth_to_halfwidth(&reading.to_katakana(), false)
}

pub(super) fn romaji(keys: &str) -> String {
    keys.chars()
        .map(|c| match c {
            'ー' => '-',
            '、' => ',',
            '。' => '.',
            '「' => '[',
            '」' => ']',
            '・' => '/',
            '　' => ' ',
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(u32::from(c) - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect()
}

pub(super) fn is_kanji(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}
