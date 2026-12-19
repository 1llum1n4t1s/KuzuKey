//! 全角で打った数字の扱い。
//!
//! 全角の数字はエンジンが数として扱わない（「１こ」が「１個」にならない）ので、入力中の打鍵には半角で持ち、
//! 返すときに全角に戻す。全角で打ったことは、打鍵の種類（`InputPiece::Key`。かなへの変換は `Character` と同じ）で覚える。

use std::collections::BTreeSet;

use kana_kanji_converter::dictionary_management::entry::DicdataElement;
use kana_kanji_converter::input_management::composing_text::ComposingText;
use kana_kanji_converter::input_management::input_piece::InputPiece;
use kana_kanji_converter::input_management::{InputElement, InputStyle};
use swift_utils::characters;

const OFFSET: u32 = '０' as u32 - '0' as u32;

fn to_half(c: char) -> Option<char> {
    match c {
        '0'..='9' => Some(c),
        '０'..='９' => char::from_u32(u32::from(c) - OFFSET),
        _ => None,
    }
}

fn to_wide(c: char) -> Option<char> {
    let half = to_half(c)?;
    char::from_u32(u32::from(half) + OFFSET)
}

/// `text` が全角の数字 1 字なら、入力中に持つ打鍵にする。
pub(crate) fn wide_element(text: &str) -> Option<InputElement> {
    let mut chars = text.chars();
    let wide = chars.next().filter(|c| ('０'..='９').contains(c))?;
    if chars.next().is_some() {
        return None;
    }
    let input = characters(&to_half(wide)?.to_string()).into_iter().next()?;
    Some(InputElement::new(
        InputPiece::Key {
            intention: None,
            input,
            modifiers: BTreeSet::new(),
        },
        InputStyle::Roman2Kana,
    ))
}

/// `text` の数字を半角にしたもの（幅の違いを除いて比べる）。
pub(crate) fn half(text: &str) -> String {
    text.chars().map(|c| to_half(c).unwrap_or(c)).collect()
}

/// `text` にある数字の数。
pub(crate) fn count(text: &str) -> usize {
    text.chars().filter(|&c| to_half(c).is_some()).count()
}

/// 数字だけの `text` を、もう一方の幅にしたもの。数字以外があれば None。
pub(crate) fn other_width(text: &str) -> Option<String> {
    let half: String = text.chars().map(to_half).collect::<Option<_>>()?;
    if half.is_empty() {
        None
    } else if half == text {
        half.chars().map(to_wide).collect()
    } else {
        Some(half)
    }
}

/// 打った数字の幅。打った順で、全角なら true。
#[derive(Default)]
pub(crate) struct Widths {
    typed: Vec<bool>,
    /// true なら、変換候補の数字は打った幅にかかわらず半角にする（`candidates.number_width`）。
    half_candidates: bool,
}

impl Widths {
    pub fn of(input: &[InputElement], half_candidates: bool) -> Self {
        let digit = |text: &str| text.chars().next().is_some_and(|c| c.is_ascii_digit());
        Self {
            typed: input
                .iter()
                .filter_map(|element| match &element.piece {
                    InputPiece::Key { input, .. } => digit(input.as_str()).then_some(true),
                    InputPiece::Character(c) => digit(c.as_str()).then_some(false),
                    InputPiece::CompositionSeparator => None,
                })
                .collect(),
            half_candidates,
        }
    }

    #[cfg(test)]
    fn typed(typed: Vec<bool>) -> Self {
        Self {
            typed,
            half_candidates: false,
        }
    }

    pub fn any_wide(&self) -> bool {
        self.typed.contains(&true)
    }

    pub fn is_wide(&self, index: usize) -> bool {
        self.typed.get(index) == Some(&true)
    }

    /// 読み `reading` を打ち直した入力にする（文節の操作で、入力中の文字を作り直すとき）。全角の数字は全角のまま覚える。
    pub fn rebuild(&self, reading: &str) -> ComposingText {
        let mut index = 0;
        let elements = characters(reading)
            .into_iter()
            .map(|character| {
                let digit = character.as_str().chars().all(|c| c.is_ascii_digit());
                let wide = digit && self.is_wide(index);
                index += usize::from(digit);
                let piece = if wide {
                    InputPiece::Key {
                        intention: None,
                        input: character,
                        modifiers: BTreeSet::new(),
                    }
                } else {
                    InputPiece::Character(character)
                };
                InputElement::new(piece, InputStyle::Direct)
            })
            .collect();
        let mut composing_text = ComposingText::default();
        composing_text.insert_at_cursor_position(elements);
        composing_text
    }

    /// 消した読みにあった数字の幅を捨てる。`start` 個目の数字から `count` 個。
    pub fn remove(&mut self, start: usize, count: usize) {
        let start = start.min(self.typed.len());
        let end = start.saturating_add(count).min(self.typed.len());
        self.typed.drain(start..end);
    }

    /// 候補の文字列の数字を、打ったときの幅にする。辞書はかなの読みからも数字を作る（「じゅうに」→「12」）ので、
    /// 読みの数字をそのまま表記にした語だけを対象にする。
    pub fn apply_candidate(&self, text: &str, data: &[DicdataElement], skip: usize) -> String {
        if self.half_candidates || !self.any_wide() {
            return text.to_string();
        }
        let mut rest = text;
        let mut index = skip;
        let mut result = String::new();
        for element in data {
            let Some(after) = rest.strip_prefix(element.word.as_str()) else {
                break;
            };
            let typed = count(&element.ruby);
            if typed > 0 && count(&element.word) == typed {
                result.push_str(&self.apply(&element.word, index));
            } else {
                result.push_str(&element.word);
            }
            index += typed;
            rest = after;
        }
        // 語に分けられない残り（打ったままのかなと数字）
        result.push_str(&self.apply(rest, index));
        result
    }

    /// `text` の数字を、打ったときの幅にする。`skip` は、`text` より前にある数字の数。
    /// 全角で打った数字が無ければ、そのまま返す。
    pub fn apply(&self, text: &str, skip: usize) -> String {
        if !self.any_wide() {
            return text.to_string();
        }
        let mut index = skip;
        text.chars()
            .map(|c| {
                let Some(half) = to_half(c) else {
                    return c;
                };
                let wide = self.typed.get(index).copied();
                index += 1;
                match wide {
                    Some(true) => to_wide(half).unwrap_or(c),
                    Some(false) => half,
                    None => c,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use kana_kanji_converter::dictionary_management::entry::DicdataElementMetadata;

    use super::*;

    #[test]
    fn digits_take_the_width_they_were_typed_in() {
        let widths = Widths::typed(vec![true, false, true]);
        assert_eq!(widths.apply("1個と2個と3個", 0), "１個と2個と３個");
        assert_eq!(widths.apply("2と3", 1), "2と３");
        // 全角で打っていなければ、辞書の語の幅は変えない
        assert_eq!(Widths::typed(vec![false]).apply("１個", 0), "１個");
        assert_eq!(other_width("12"), Some("１２".to_string()));
        assert_eq!(other_width("１２"), Some("12".to_string()));
        assert_eq!(other_width("1こ"), None);
    }

    #[test]
    fn half_candidates_ignore_the_typed_width() {
        let element = |word: &str, ruby: &str| {
            DicdataElement::new(word, ruby, 0, 0, 0, 0.0, 0.0, DicdataElementMetadata::EMPTY)
        };
        let data = [element("3", "3"), element("台", "ダイ")];
        let mut widths = Widths::typed(vec![true]);
        assert_eq!(widths.apply_candidate("3台", &data, 0), "３台");
        widths.half_candidates = true;
        assert_eq!(widths.apply_candidate("3台", &data, 0), "3台");
        // 打った読みの表示は、打った幅のまま
        assert_eq!(widths.apply("3だい", 0), "３だい");
    }

    #[test]
    fn digits_made_from_kana_keep_their_width() {
        let element = |word: &str, ruby: &str| {
            DicdataElement::new(word, ruby, 0, 0, 0, 0.0, 0.0, DicdataElementMetadata::EMPTY)
        };
        let data = [
            element("12", "ジュウニ"),
            element("時に", "ジニ"),
            element("1", "1"),
        ];
        let widths = Widths::typed(vec![true]);
        assert_eq!(widths.apply_candidate("12時に1", &data, 0), "12時に１");

        let mut widths = Widths::typed(vec![true, false, true]);
        widths.remove(0, 1);
        assert_eq!(widths.apply("23", 0), "2３");
    }
}
