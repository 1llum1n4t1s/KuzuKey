//! 変換候補の表示用の文字列と、確定する文字数の変換。

use kana_kanji_converter::converter_api::Candidate;
use kana_kanji_converter::input_management::composing_text::{ComposingCount, ComposingText};
use swift_utils::characters;

/// 候補の読みが `hiragana` の残りを超えるときは、残りのかなをそのまま足して終える。
/// 文字数は Swift の `Character`（書記素クラスタ）で数える。
pub fn construct_candidate_string(candidate: &Candidate, hiragana: &str) -> String {
    let chars = characters(hiragana);
    let mut remaining = chars.as_slice();
    let mut result = String::new();

    for element in &candidate.data {
        let ruby_length = characters(&element.ruby).len();
        let Some(rest) = remaining.get(ruby_length..) else {
            result.extend(remaining.iter().map(|c| c.as_str()));
            break;
        };
        remaining = rest;
        result.push_str(&element.word);
    }

    result
}

/// 候補が表す読み（ひらがな）。打った読みより先まで読む候補（予測）は、読みが定まらないので空。
pub fn candidate_reading(candidate: &Candidate, fitting: usize) -> String {
    if fitting != candidate.data.len() {
        return String::new();
    }
    candidate
        .data
        .iter()
        .flat_map(|element| element.ruby.chars())
        .map(|c| match c {
            '\u{30A1}'..='\u{30F6}' => char::from_u32(u32::from(c) - 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// 候補の先頭から、読みが `length` 文字に収まる語の数。語の数より小さければ、打った読みより先まで読む
/// 候補（予測）。
pub fn fitting_count(candidate: &Candidate, length: usize) -> usize {
    let mut rest = length;
    candidate
        .data
        .iter()
        .take_while(|element| {
            let left = rest.checked_sub(characters(&element.ruby).len());
            rest = left.unwrap_or(0);
            left.is_some()
        })
        .count()
}

/// `before` から `after` までに消えた、打鍵（`input`）の数。proto の `corresponding_count` に使う。
///
/// `SurfaceCount` が独立セグメント（「きゃ」のようにまとめて変換される打鍵）の途中を指すと、
/// エンジンはそのセグメントをかなに置き換えてから削除するので、この値は近似になる。
pub fn wire_count(before: &ComposingText, after: &ComposingText) -> i32 {
    let removed = before.input().len().saturating_sub(after.input().len());
    i32::try_from(removed).unwrap_or(i32::MAX)
}

/// `ShrinkText` の offset を、エンジンに渡す件数にする。
///
/// 直前に返した候補のうち `corresponding_count` が一致する最初のものの件数を使う。
/// 一致しなければ、offset を打鍵数の範囲に収めて打鍵数として扱う。
pub fn shrink_count<'a>(
    candidates: impl IntoIterator<Item = (i32, &'a ComposingCount)>,
    offset: i32,
    input_length: usize,
) -> ComposingCount {
    if let Some((_, count)) = candidates.into_iter().find(|(wire, _)| *wire == offset) {
        return count.clone();
    }

    let offset = usize::try_from(offset).unwrap_or(0).min(input_length);
    ComposingCount::InputCount(isize::try_from(offset).unwrap_or(isize::MAX))
}

#[cfg(test)]
mod tests {
    use kana_kanji_converter::dictionary_management::entry::{
        DicdataElement, DicdataElementMetadata,
    };
    use kana_kanji_converter::input_management::InputStyle;

    use super::*;

    fn candidate(words: &[(&str, &str)]) -> Candidate {
        let data = words
            .iter()
            .map(|(word, ruby)| {
                DicdataElement::new(*word, *ruby, 0, 0, 0, 0.0, 0.0, {
                    DicdataElementMetadata::EMPTY
                })
            })
            .collect();
        Candidate::new("", 0.0, ComposingCount::InputCount(0), 0, data, true, false)
    }

    fn typed(input: &str) -> ComposingText {
        let mut text = ComposingText::default();
        text.insert_str_at_cursor_position(input, &InputStyle::Roman2Kana);
        text
    }

    /// (`corresponding_count`, 残るかな)
    fn completed(input: &str, count: &ComposingCount) -> (i32, String) {
        let before = typed(input);
        let mut after = before.clone();
        after.prefix_complete(count);
        (
            wire_count(&before, &after),
            after.convert_target().to_string(),
        )
    }

    #[test]
    fn candidate_string_replaces_readings_with_words() {
        let candidate = candidate(&[("今日", "キョウ"), ("は", "ハ")]);
        assert_eq!(
            construct_candidate_string(&candidate, "きょうはれ"),
            "今日は"
        );
    }

    #[test]
    fn candidate_string_keeps_the_rest_when_reading_is_longer() {
        let candidate = candidate(&[("今日", "キョウ"), ("晴れ", "ハレ")]);
        assert_eq!(construct_candidate_string(&candidate, "きょうは"), "今日は");
    }

    #[test]
    fn candidate_string_counts_grapheme_clusters() {
        // 「か」＋結合濁点は 1 文字
        let candidate = candidate(&[("蛾", "ガ"), ("木", "キ")]);
        assert_eq!(
            construct_candidate_string(&candidate, "か\u{3099}き"),
            "蛾木"
        );
    }

    #[test]
    fn candidate_reading_is_hiragana_and_empty_for_predictions() {
        let candidate = candidate(&[("今日", "キョウ"), ("は", "ハ")]);
        assert_eq!(candidate_reading(&candidate, 2), "きょうは");
        assert_eq!(candidate_reading(&candidate, 1), "");
    }

    #[test]
    fn fitting_count_stops_at_the_word_that_reads_beyond_the_input() {
        let candidate = candidate(&[("今日", "キョウ"), ("晴れ", "ハレ")]);
        assert_eq!(fitting_count(&candidate, 5), 2);
        assert_eq!(fitting_count(&candidate, 4), 1);
        assert_eq!(fitting_count(&candidate, 2), 0);
    }

    #[test]
    fn input_count_is_sent_as_is() {
        assert_eq!(
            completed("kyouha", &ComposingCount::InputCount(4)),
            (4, "は".to_string())
        );
    }

    #[test]
    fn surface_count_over_whole_segments_is_converted_to_keystrokes() {
        // 「きょう」の 3 文字は 4 打鍵
        assert_eq!(
            completed("kyouha", &ComposingCount::SurfaceCount(3)),
            (4, "は".to_string())
        );
    }

    #[test]
    fn composite_count_is_converted_to_keystrokes() {
        let count = ComposingCount::Composite(
            Box::new(ComposingCount::InputCount(4)),
            Box::new(ComposingCount::SurfaceCount(1)),
        );
        assert_eq!(completed("kyouhare", &count), (6, "れ".to_string()));
    }

    #[test]
    fn surface_count_inside_a_segment_is_approximate() {
        // 「きゃ」（kya の 3 打鍵）の途中で切ると、残りの「ゃ」は打鍵ではなくかなになる
        assert_eq!(
            completed("kya", &ComposingCount::SurfaceCount(1)),
            (2, "ゃ".to_string())
        );
    }

    #[test]
    fn shrink_uses_the_first_candidate_with_the_same_wire_count() {
        let candidates = [
            (4, ComposingCount::SurfaceCount(3)),
            (4, ComposingCount::InputCount(4)),
        ];
        assert!(matches!(
            shrink_count(candidates.iter().map(|(wire, count)| (*wire, count)), 4, 6),
            ComposingCount::SurfaceCount(3)
        ));
    }

    #[test]
    fn shrink_offset_without_a_candidate_is_clamped_to_the_input() {
        for (offset, expected) in [(-1, 0), (0, 0), (3, 3), (6, 6), (200, 6), (i32::MAX, 6)] {
            let count = shrink_count([], offset, 6);
            assert!(
                matches!(count, ComposingCount::InputCount(n) if n == expected),
                "offset {offset}: {count:?}"
            );
        }
    }
}
