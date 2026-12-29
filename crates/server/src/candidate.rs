//! 変換候補の表示用の文字列と、確定する文字数の変換。

use std::collections::{HashMap, HashSet};

use kana_kanji_converter::converter_api::Candidate;
use kana_kanji_converter::dictionary_management::entry::DicdataElementMetadata;
use kana_kanji_converter::input_management::composing_text::{ComposingCount, ComposingText};
use swift_utils::{character_count, Character};

/// 候補の読みが `reading` の残りを超えるときは、残りのかなをそのまま足して終える。
/// 文字数は Swift の `Character`（書記素クラスタ）で数える。
pub fn construct_candidate_string(candidate: &Candidate, reading: &[Character]) -> String {
    let mut remaining = reading;
    let mut result = String::new();

    for element in &candidate.data {
        let ruby_length = character_count(&element.ruby);
        let Some(rest) = remaining.get(ruby_length..) else {
            result.extend(remaining.iter().map(|c| c.as_str()));
            break;
        };
        remaining = rest;
        result.push_str(&element.word);
    }

    result
}

/// ユーザー辞書にある、小文字の英字で始まる語の（読み, 表記）。読みは片仮名。
pub type RegisteredEnglish = HashSet<(String, String)>;

/// 小文字で始まる英単語の候補（`support`）のすぐ後ろに、先頭を大文字にした候補（`Support`）を足す。
/// 同じ文字列の候補がすでにあれば足さない。足した候補は、選ぶと大文字の語として学習する。
/// ユーザー辞書の語（`registered`）は、登録したとおりの表記だけを出す。
pub fn with_capitalized(
    candidates: Vec<Candidate>,
    registered: &RegisteredEnglish,
) -> Vec<Candidate> {
    let capitalized: Vec<Option<Candidate>> = candidates
        .iter()
        .map(|candidate| {
            if candidate.data.first().is_some_and(|element| {
                registered.contains(&(element.ruby.clone(), element.word.clone()))
            }) {
                return None;
            }
            capitalize(candidate).filter(|upper| candidates.iter().all(|c| c.text != upper.text))
        })
        .collect();
    let mut result = Vec::with_capacity(candidates.len() * 2);
    let mut added = Vec::new();
    for (candidate, upper) in candidates.into_iter().zip(capitalized) {
        result.push(candidate);
        if let Some(upper) = upper {
            if !added.contains(&upper.text) {
                added.push(upper.text.clone());
                result.push(upper);
            }
        }
    }
    result
}

/// 読み全体（`reading`。片仮名）を変換した候補の先頭が、読みをそのまま片仮名にしたもの（アフター）なら、
/// 同じ読みの英単語の候補（after）をそのすぐ後ろに寄せる。表から足した英単語は点数が低く、読みを細かく
/// 区切った候補（溢たー）より後ろに並ぶため。読みより先まで読む候補（予測）の位置は変えない。
pub fn with_english_after_katakana(
    mut candidates: Vec<Candidate>,
    reading: &str,
) -> Vec<Candidate> {
    let Some(katakana) = candidates
        .iter()
        .position(|candidate| ruby(candidate) == reading)
    else {
        return candidates;
    };
    if candidates[katakana].text != reading {
        return candidates;
    }
    let found = candidates
        .iter()
        .skip(katakana + 1)
        .position(|candidate| is_english(candidate) && ruby(candidate) == reading);
    if let Some(at) = found {
        let english = candidates.remove(katakana + 1 + at);
        candidates.insert(katakana + 1, english);
    }
    candidates
}

/// 候補の読み（片仮名のまま）。
fn ruby(candidate: &Candidate) -> String {
    candidate
        .data
        .iter()
        .map(|element| element.ruby.as_str())
        .collect()
}

/// かなの読みで引いた英単語の候補か。
fn is_english(candidate: &Candidate) -> bool {
    let Some(first) = candidate.text.chars().next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && candidate.text.is_ascii()
        && candidate
            .data
            .first()
            .is_some_and(|element| element.word.starts_with(first))
        && candidate
            .data
            .iter()
            .all(|element| element.word.is_ascii() && !element.ruby.is_ascii())
}

/// かなの読みで引いた、小文字で始まる英単語の候補なら、先頭を大文字にしたもの。
/// メールアドレスや URL など、単語に使わない文字を含むものは対象にしない。
fn capitalize(candidate: &Candidate) -> Option<Candidate> {
    let first = candidate.text.chars().next()?;
    let is_word = |c: char| c.is_ascii_alphabetic() || matches!(c, ' ' | '-' | '\'');
    if !first.is_ascii_lowercase() || !candidate.text.chars().all(is_word) || !is_english(candidate)
    {
        return None;
    }
    let upper = |text: &str| {
        let mut text = text.to_string();
        text[..1].make_ascii_uppercase();
        text
    };
    let mut capitalized = candidate.clone();
    capitalized.text = upper(&candidate.text);
    let element = capitalized.data.first_mut()?;
    element.word = upper(&element.word);
    // 大文字の語はまだ覚えていない
    element.metadata.remove(DicdataElementMetadata::IS_LEARNED);
    Some(capitalized)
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
            let left = rest.checked_sub(character_count(&element.ruby));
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

/// 候補ごとの、確定したあとに残る読みと、確定する打鍵の数。
///
/// 入力を複製して `prefix_complete` するたびに、残りの読みを入力の全体から作り直すので、1 回の仕事が
/// 入力の長さに比例する。候補は数百件あるのに、確定する件数の種類は少ないので、件数ごとに 1 回だけ計算する。
pub struct Completions<'a> {
    text: &'a ComposingText,
    done: HashMap<Vec<(bool, isize)>, (i32, String)>,
}

impl<'a> Completions<'a> {
    pub fn new(text: &'a ComposingText) -> Self {
        Self {
            text,
            done: HashMap::new(),
        }
    }

    /// `count` を確定したあとの (`wire_count`, 残る読み)。
    pub fn of(&mut self, count: &ComposingCount) -> (i32, String) {
        let mut key = Vec::new();
        flatten(count, &mut key);
        if let Some(found) = self.done.get(&key) {
            return found.clone();
        }

        let mut after = self.text.clone();
        after.prefix_complete(count);
        let found = (
            wire_count(self.text, &after),
            after.convert_target().to_string(),
        );
        self.done.insert(key, found.clone());
        found
    }
}

/// `prefix_complete` が順に行う操作（種類と件数）の並び。同じ並びなら結果も同じ。
fn flatten(count: &ComposingCount, into: &mut Vec<(bool, isize)>) {
    match count {
        ComposingCount::InputCount(n) => into.push((false, *n)),
        ComposingCount::SurfaceCount(n) => into.push((true, *n)),
        ComposingCount::Composite(left, right) => {
            flatten(left, into);
            flatten(right, into);
        }
    }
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
    use swift_utils::characters;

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
    fn candidate_string_keeps_the_rest_when_reading_is_longer() {
        let candidate = candidate(&[("今日", "キョウ"), ("晴れ", "ハレ")]);
        let reading = characters("きょうは");
        assert_eq!(construct_candidate_string(&candidate, &reading), "今日は");
    }

    #[test]
    fn candidate_string_counts_grapheme_clusters() {
        // 「か」＋結合濁点は 1 文字
        let candidate = candidate(&[("蛾", "ガ"), ("木", "キ")]);
        assert_eq!(
            construct_candidate_string(&candidate, &characters("か\u{3099}き")),
            "蛾木"
        );
    }

    fn texts(candidates: &[Candidate]) -> Vec<&str> {
        candidates.iter().map(|c| c.text.as_str()).collect()
    }

    fn word(text: &str, ruby: &str) -> Candidate {
        let mut candidate = candidate(&[(text, ruby)]);
        candidate.text = text.into();
        candidate
    }

    #[test]
    fn capitalized_english_follows_the_lowercase_word() {
        let mut learned = word("support", "サポート");
        learned.data[0].metadata = DicdataElementMetadata::IS_LEARNED;
        let result = with_capitalized(
            vec![
                word("サポート", "サポート"),
                learned,
                word("online support", "オンラインサポート"),
                word("差ポート", "サポート"),
            ],
            &RegisteredEnglish::new(),
        );
        assert_eq!(
            texts(&result),
            [
                "サポート",
                "support",
                "Support",
                "online support",
                "Online support",
                "差ポート"
            ]
        );
        // 選ぶと大文字の語を覚える（小文字の語を覚えた印は引き継がない）
        assert_eq!(result[2].data[0].word, "Support");
        assert!(result[2].data[0].metadata.is_empty());
    }

    #[test]
    fn capitalized_english_is_not_added_twice_or_for_other_words() {
        let result = with_capitalized(
            vec![
                word("support", "サポート"),
                word("Support", "サポート"),
                word("Caterium", "カテリウム"),
                word("ok", "ok"),
                word("support", "サポート"),
            ],
            &RegisteredEnglish::new(),
        );
        assert_eq!(
            texts(&result),
            ["support", "Support", "Caterium", "ok", "support"]
        );
    }

    #[test]
    fn registered_words_and_addresses_are_not_capitalized() {
        let registered = RegisteredEnglish::from([("サポ".into(), "support".into())]);
        let result = with_capitalized(
            vec![
                word("support", "サポ"),
                word("taro@example.com", "タロ"),
                word("example.com/a", "サイト"),
                word("don't", "ドント"),
            ],
            &registered,
        );
        assert_eq!(
            texts(&result),
            [
                "support",
                "taro@example.com",
                "example.com/a",
                "don't",
                "Don't"
            ]
        );
        // 同じ表記でも、別の読みで引いた辞書の語には足す
        assert_eq!(
            texts(&with_capitalized(
                vec![word("support", "サポート")],
                &registered
            )),
            ["support", "Support"]
        );
    }

    #[test]
    fn english_moves_next_to_the_katakana_word() {
        // 先頭の予測（アフターケア）はそのまま
        let result = with_english_after_katakana(
            vec![
                word("アフターケア", "アフターケア"),
                word("アフター", "アフター"),
                candidate(&[("溢", "アフ"), ("たー", "ター")]),
                word("afternoon", "アフタヌーン"),
                word("after", "アフター"),
                word("After", "アフター"),
            ],
            "アフター",
        );
        assert_eq!(
            result.iter().map(|c| c.text.as_str()).collect::<Vec<_>>()[..3],
            ["アフターケア", "アフター", "after"]
        );
        assert_eq!(result.len(), 6);
    }

    #[test]
    fn english_stays_when_the_first_is_not_the_katakana_reading() {
        for first in [word("溢たー", "アフター"), word("after", "アフター")] {
            let candidates = vec![
                first,
                word("アフター", "アフター"),
                word("ア", "ア"),
                word("after", "アフター"),
            ];
            let before: Vec<String> = candidates.iter().map(|c| c.text.clone()).collect();
            let after: Vec<String> = with_english_after_katakana(candidates, "アフター")
                .iter()
                .map(|c| c.text.clone())
                .collect();
            assert_eq!(after, before);
        }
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
    fn completions_are_converted_to_keystrokes() {
        for (input, count, wire, rest) in [
            // 「きょう」の 3 文字は 4 打鍵
            ("kyouha", ComposingCount::SurfaceCount(3), 4, "は"),
            (
                "kyouhare",
                ComposingCount::Composite(
                    Box::new(ComposingCount::InputCount(4)),
                    Box::new(ComposingCount::SurfaceCount(1)),
                ),
                6,
                "れ",
            ),
            // 「きゃ」（kya の 3 打鍵）の途中で切ると、残りの「ゃ」は打鍵ではなくかなになる
            ("kya", ComposingCount::SurfaceCount(1), 2, "ゃ"),
        ] {
            let text = typed(input);
            assert_eq!(
                Completions::new(&text).of(&count),
                (wire, rest.to_string()),
                "{input}"
            );
        }
    }

    #[test]
    fn completions_equal_completing_a_copy_and_are_reused() {
        let input = "kyouhaharetadesu";
        let before = typed(input);
        let mut completions = Completions::new(&before);
        let counts = [
            ComposingCount::InputCount(3),
            ComposingCount::SurfaceCount(2),
            ComposingCount::composite(
                ComposingCount::InputCount(2),
                ComposingCount::SurfaceCount(1),
            ),
            ComposingCount::InputCount(3),
            ComposingCount::InputCount(1000),
        ];
        for count in &counts {
            assert_eq!(completions.of(count), completed(input, count));
        }
        // 同じ件数は 1 回だけ計算して使い回す
        assert_eq!(completions.done.len(), counts.len() - 1);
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
