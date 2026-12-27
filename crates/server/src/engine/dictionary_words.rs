//! 辞書が 1 語としている読みを、Zenzai が 2 語以上に分けた表記を先頭にしない（ADR-048）。
//! 「みしてい」は「未指定」で「見四手井」にせず、文の中の「ふたいほ」も「不逮捕」にする。

use kana_kanji_converter::converter_api::candidate::Candidate;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};

use super::*;

/// これより短い読みは、助詞などの分け方を Zenzai に任せる。
const MIN_READING: usize = 3;

impl Engine {
    /// 先頭の候補のうち、辞書だけの変換（`dictionary`。`reading` の先頭からの読み）が 1 語にしている
    /// 部分を、その語に置き換えた候補を先頭にする。元の候補は次に残す。
    pub(super) fn keep_dictionary_words(
        &mut self,
        reading: &str,
        dictionary: &Candidate,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        if !self.uses_zenzai() {
            return;
        }
        let Some((_, wire, top)) = self.last_candidates.first() else {
            return;
        };
        let wire = *wire;
        if !reads_as(top, reading) {
            return;
        }
        // 学習で覚えただけの表記（以前に確定した「見シテイ」など）は、文の中に入れない
        let converter = &mut self.converter;
        let is_word = |element: &DicdataElement| {
            !element
                .metadata
                .contains(DicdataElementMetadata::IS_LEARNED)
                || element
                    .metadata
                    .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY)
                || converter
                    .standard_words(&element.ruby)
                    .iter()
                    .any(|word| word.word == element.word)
        };
        let Some(spliced) = splice(top, dictionary, is_word) else {
            return;
        };
        let Some(spliced) = self.usable(vec![spliced]).pop() else {
            return;
        };
        let text = construct_candidate_string(&spliced, &characters(reading));
        // `suggestions` と `last_candidates` は同じ順に並ぶ
        if let Some(index) = suggestions.iter().position(|s| s.text == text) {
            if let Some(front) = suggestions.get_mut(..=index) {
                front.rotate_right(1);
            }
            if let Some(front) = self.last_candidates.get_mut(..=index) {
                front.rotate_right(1);
            }
        } else {
            suggestions.insert(
                0,
                proto::Suggestion {
                    text: text.clone(),
                    subtext: String::new(),
                    corresponding_count: wire,
                    learned: learned(&spliced),
                    reading: reading.to_string(),
                    note: String::new(),
                },
            );
            self.last_candidates.insert(0, (text, wire, spliced));
        }
        self.reordered = true;
    }
}

/// 読みの切れ目がそろう区間ごとに比べ、`dictionary` が漢字を含む 1 語（`is_word`）で `top` が 2 語以上の
/// 区間をその語に置き換える。`dictionary` が `top` の途中までなら、後ろは `top` のまま。置き換える区間が
/// 無ければ None。
fn splice(
    top: &Candidate,
    dictionary: &Candidate,
    mut is_word: impl FnMut(&DicdataElement) -> bool,
) -> Option<Candidate> {
    let length = |element: &DicdataElement| element.ruby.chars().count();
    let (mut ours, mut theirs) = (top.data.as_slice(), dictionary.data.as_slice());
    let mut data = Vec::new();
    let mut replaced = false;
    let mut replaced_end = false;
    'spans: while let (Some(our), Some(their)) = (ours.first(), theirs.first()) {
        let (mut mine, mut its) = (1, 1);
        let (mut a, mut b) = (length(our), length(their));
        while a != b {
            if a < b {
                let Some(next) = ours.get(mine) else {
                    break 'spans;
                };
                a += length(next);
                mine += 1;
            } else {
                let Some(next) = theirs.get(its) else {
                    break 'spans;
                };
                b += length(next);
                its += 1;
            }
        }
        let (span, rest) = ours.split_at(mine);
        replaced_end = its == 1
            && mine >= 2
            && a >= MIN_READING
            && their.word.chars().any(is_kanji)
            && span.iter().map(|e| e.word.as_str()).collect::<String>() != their.word
            && is_word(their);
        if replaced_end {
            data.push(their.clone());
            replaced = true;
        } else {
            data.extend_from_slice(span);
        }
        ours = rest;
        theirs = theirs.get(its..)?;
    }
    replaced_end &= ours.is_empty();
    data.extend_from_slice(ours);
    if !replaced {
        return None;
    }
    let mut spliced = top.clone();
    spliced.text = data.iter().map(|element| element.word.as_str()).collect();
    spliced.data = data;
    if replaced_end {
        spliced.last_mid = dictionary.last_mid;
    }
    Some(spliced)
}

pub(super) fn is_kanji(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

#[cfg(test)]
mod tests {
    use kana_kanji_converter::input_management::ComposingCount;

    use super::*;

    /// (表記, 読み) の並びの候補。
    fn candidate(last_mid: i64, words: &[(&str, &str)]) -> Candidate {
        let data = words
            .iter()
            .map(|(word, ruby)| {
                DicdataElement::new(
                    word.to_string(),
                    ruby.to_string(),
                    0,
                    0,
                    0,
                    0.0,
                    0.0,
                    DicdataElementMetadata::EMPTY,
                )
            })
            .collect();
        Candidate::new(
            "",
            0.0,
            ComposingCount::InputCount(0),
            last_mid,
            data,
            false,
            false,
        )
    }

    fn spliced(top: &[(&str, &str)], dictionary: &[(&str, &str)]) -> Option<(String, i64)> {
        splice(&candidate(1, top), &candidate(2, dictionary), |_| true)
            .map(|c| (c.text, c.last_mid))
    }

    #[test]
    fn a_split_word_is_replaced_only_in_its_span() {
        let top = [("は", "ハ"), ("高い", "ダカイ"), ("っ", "ッ"), ("た", "タ")];
        let dictionary = [("裸", "ハダカ"), ("行っ", "イッ"), ("た", "タ")];
        assert_eq!(spliced(&top, &dictionary), None);
        let top = [("見", "ミ"), ("四手井", "シテイ"), ("だ", "ダ")];
        let dictionary = [("未指定", "ミシテイ"), ("だ", "ダ")];
        assert_eq!(
            spliced(&top, &dictionary),
            Some(("未指定だ".to_string(), 1))
        );
    }

    #[test]
    fn a_replaced_end_takes_the_dictionary_last_mid() {
        let top = [("見", "ミ"), ("四手井", "シテイ")];
        assert_eq!(
            spliced(&top, &[("未指定", "ミシテイ")]),
            Some(("未指定".to_string(), 2))
        );
    }

    #[test]
    fn letters_still_being_typed_are_kept() {
        let top = [("見", "ミ"), ("四手井", "シテイ"), ("k", "k")];
        assert_eq!(
            spliced(&top, &[("未指定", "ミシテイ")]),
            Some(("未指定k".to_string(), 1))
        );
    }

    #[test]
    fn short_kana_and_same_spellings_are_left_to_zenzai() {
        assert_eq!(
            spliced(&[("荷", "ニ"), ("歯", "ハ")], &[("庭", "ニハ")]),
            None
        );
        let top = [("わか", "ワカ"), ("った", "ッタ")];
        assert_eq!(spliced(&top, &[("わかった", "ワカッタ")]), None);
        let top = [("未", "ミ"), ("指定", "シテイ")];
        assert_eq!(spliced(&top, &[("未指定", "ミシテイ")]), None);
    }

    #[test]
    fn a_word_no_dictionary_has_is_not_used() {
        let top = candidate(1, &[("見", "ミ"), ("四手井", "シテイ")]);
        let dictionary = candidate(2, &[("見シテイ", "ミシテイ")]);
        assert!(splice(&top, &dictionary, |_| false).is_none());
    }
}
