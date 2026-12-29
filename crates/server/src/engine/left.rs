//! 入力中の読みのすぐ左に確定した単語。
//!
//! 続きを変換するときに、エンジンが文の途中と同じように前の単語とのつながりを見る（ADR-038）。
//! 左の文章だけからは単語の品詞が分からないので、この server で確定した単語を覚えておき、
//! アプリの文章と合う間だけ使う。

use kana_kanji_converter::dictionary_management::entry::CIDData;

use super::dictionary_words::is_kanji;
use super::*;

/// 覚えておく単語の数の上限
const LIMIT: usize = 16;

/// 確定した文字列が分からないことを表す `left_end`（U+FFFC）
const UNKNOWN: char = '\u{fffc}';

impl Engine {
    /// 単語の分からない文字列が確定したので、その続きでは左の単語を使わず、この入力は履歴にも残さない。
    pub fn forget_left(&mut self) {
        self.left.clear();
        self.left_end = UNKNOWN.to_string();
        self.unit.invalidate();
    }

    /// 変換に渡す左の単語。Zenzai は左の文章を自分で見るので、使わない。
    pub(super) fn left_words(&self) -> Vec<DicdataElement> {
        if self.uses_zenzai() {
            Vec::new()
        } else {
            self.left.clone()
        }
    }

    /// すぐ左の語の右の品詞。左の文章の語が分からないときは名詞とみなし、文章が無いか、句読点・開き括弧・
    /// 数の前に付く字で終わるか、行の始めのときは None。
    pub(super) fn word_before(&self) -> Option<i64> {
        let mut chars = self.left_end.chars().rev();
        let end = chars.next();
        // 「予約」「落第」のように、漢字に続く「第」「約」は数に付かない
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

    /// `text` を確定した後の、左の単語にする。`words` は `text` を作る単語で、
    /// 途中までしか分からないときは、分かる終わりの部分だけを残す。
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

/// `left_end` に残す、`text` の終わりの 2 字。
pub(super) fn end_of(text: &str) -> String {
    let start = text.char_indices().rev().nth(1);
    text[start.map_or(0, |(index, _)| index)..].to_string()
}

/// 単語のうち、`text` の終わりと表記が合う、後ろに続く部分だけを残す。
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
