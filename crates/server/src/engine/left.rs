use kana_kanji_converter::dictionary_management::entry::CIDData;

use super::kinds::is_kanji;
use super::*;

const LIMIT: usize = 16;

const UNKNOWN: char = '\u{fffc}';

impl Engine {
    pub fn forget_left(&mut self) {
        self.left.clear();
        self.left_end = UNKNOWN.to_string();
        self.unit.invalidate();
    }

    pub(super) fn left_words(&self) -> Vec<DicdataElement> {
        if self.has_model() {
            Vec::new()
        } else {
            self.left.clone()
        }
    }

    pub(super) fn word_before(&self) -> Option<i64> {
        let mut chars = self.left_end.chars().rev();
        let end = chars.next();
        let prefix = matches!(end, Some('第' | '約')) && !chars.next().is_some_and(is_kanji);
        let word = end.filter(|c| {
            !prefix
                && !c.is_whitespace()
                && !c.is_numeric()
                && !"、。，．,.!?！？「『（(【［[｛{〈《".contains(*c)
        });
        self.left
            .last()
            .map(|word| CIDData::base(word.rcid))
            .or(word.map(|_| CIDData::一般名詞.cid()))
    }

    pub(super) fn extend_left(&mut self, text: &str, mut words: Vec<DicdataElement>) {
        if text.is_empty() {
            return;
        }
        self.left_end = end_of(&format!("{}{text}", self.left_end));
        let all = words.len();
        keep_matching(&mut words, text);
        let length: usize = words.iter().map(|element| element.word.len()).sum();
        if words.len() < all || length < text.len() {
            self.left.clear();
        }
        self.left.append(&mut words);
        let extra = self.left.len().saturating_sub(LIMIT);
        self.left.drain(..extra);
    }
}

pub(super) fn end_of(text: &str) -> String {
    let start = text.char_indices().rev().nth(1);
    text[start.map_or(0, |(index, _)| index)..].to_string()
}

pub(super) fn keep_matching(words: &mut Vec<DicdataElement>, text: &str) {
    let mut rest = text;
    let mut start = words.len();
    while let Some((index, head)) = start
        .checked_sub(1)
        .and_then(|index| Some((index, rest.strip_suffix(words.get(index)?.word.as_str())?)))
    {
        (start, rest) = (index, head);
    }
    words.drain(..start);
}
