use std::cmp::Ordering;

use swift_utils::{Character, characters, nfc};

pub(crate) use swift_utils::{character_count as count_of, has_prefix_string};

pub(crate) fn same_string(a: &str, b: &str) -> bool {
    a == b || nfc(a) == nfc(b)
}

pub(crate) fn key_of(string: &str) -> String {
    nfc(string).into_owned()
}

pub(crate) fn join(chars: &[Character]) -> String {
    chars.iter().map(Character::as_str).collect()
}

pub(crate) fn has_suffix_string(string: &str, suffix: &str) -> bool {
    let suffix_chars = characters(suffix);
    let chars = characters(string);
    chars.len() >= suffix_chars.len()
        && chars
            .iter()
            .rev()
            .zip(suffix_chars.iter().rev())
            .all(|(a, b)| a == b)
}

pub(crate) fn drop_first(string: &str, count: usize) -> String {
    let chars = characters(string);
    chars
        .get(count.min(chars.len())..)
        .map(join)
        .unwrap_or_default()
}

pub(crate) fn drop_last(string: &str, count: usize) -> String {
    let chars = characters(string);
    chars
        .get(..chars.len().saturating_sub(count))
        .map(join)
        .unwrap_or_default()
}

pub(crate) fn prefix_string(string: &str, count: usize) -> String {
    let chars = characters(string);
    chars
        .get(..count.min(chars.len()))
        .map(join)
        .unwrap_or_default()
}

pub(crate) fn suffix_string(string: &str, count: usize) -> String {
    let chars = characters(string);
    chars
        .get(chars.len().saturating_sub(count)..)
        .map(join)
        .unwrap_or_default()
}

pub(crate) fn sort_by_less<T>(items: &mut [T], mut less: impl FnMut(&T, &T) -> bool) {
    items.sort_by(|a, b| {
        if less(a, b) {
            Ordering::Less
        } else if less(b, a) {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    });
}

pub(crate) fn sorted_by_less<T: Clone>(items: &[T], less: impl FnMut(&T, &T) -> bool) -> Vec<T> {
    let mut result = items.to_vec();
    sort_by_less(&mut result, less);
    result
}

#[expect(
    clippy::expect_used,
    reason = "swift-algorithms の precondition(count >= 0) は負で停止する"
)]
pub(crate) fn min_count<T>(
    items: impl IntoIterator<Item = T>,
    count: isize,
    less: impl FnMut(&T, &T) -> bool,
) -> Vec<T> {
    let count =
        usize::try_from(count).expect("Cannot find a minimum with a negative count of elements!");
    if count == 0 {
        return Vec::new();
    }
    let mut result: Vec<T> = items.into_iter().collect();
    sort_by_less(&mut result, less);
    result.truncate(count);
    result
}

pub(crate) fn max_by_less<T>(
    items: impl IntoIterator<Item = T>,
    mut less: impl FnMut(&T, &T) -> bool,
) -> Option<T> {
    let mut iterator = items.into_iter();
    let mut result = iterator.next()?;
    for item in iterator {
        if less(&result, &item) {
            result = item;
        }
    }
    Some(result)
}

#[expect(
    clippy::expect_used,
    reason = "Swift の強制アンラップ `!` は nil で停止する"
)]
pub(crate) fn unwrap_or_trap<T>(value: Option<T>) -> T {
    value.expect("Unexpectedly found nil while unwrapping an Optional value")
}

#[expect(clippy::expect_used, reason = "Swift の配列は負の添字で停止する")]
pub(crate) fn to_index(value: isize) -> usize {
    usize::try_from(value).expect("Negative array index")
}

pub(crate) fn to_isize(value: usize) -> isize {
    isize::try_from(value).unwrap_or(isize::MAX)
}

pub(crate) fn split_characters(
    string: &str,
    separator: &str,
    omitting_empty_subsequences: bool,
) -> Vec<String> {
    let separator = Character::new(separator);
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    for character in characters(string) {
        if Some(&character) == separator.as_ref() {
            parts.push(std::mem::take(&mut current));
        } else {
            current.push_str(character.as_str());
        }
    }
    parts.push(current);
    if omitting_empty_subsequences {
        parts.retain(|part| !part.is_empty());
    }
    parts
}

pub(crate) fn is_ascii_digit_character(character: &Character) -> bool {
    let bytes = character.as_str().as_bytes();
    matches!(bytes, [b'0'..=b'9'])
}

pub(crate) fn parse_int(string: &str) -> Option<i64> {
    string.parse::<i64>().ok()
}

pub(crate) fn parse_isize(string: &str) -> Option<isize> {
    string.parse::<isize>().ok()
}

pub(crate) fn parse_int_radix16(string: &str) -> Option<i64> {
    i64::from_str_radix(string, 16).ok()
}

#[expect(clippy::expect_used, reason = "Swift の `+` は桁あふれで停止する")]
pub(crate) fn add_or_trap(lhs: i64, rhs: i64) -> i64 {
    lhs.checked_add(rhs).expect("Arithmetic operation overflow")
}

#[expect(clippy::expect_used, reason = "Swift の `*` は桁あふれで停止する")]
pub(crate) fn mul_or_trap(lhs: i64, rhs: i64) -> i64 {
    lhs.checked_mul(rhs).expect("Arithmetic operation overflow")
}

pub(crate) fn element(
    word: impl Into<String>,
    ruby: impl Into<String>,
    cid: i64,
    mid: i64,
    value: crate::PValue,
) -> crate::dictionary_management::entry::DicdataElement {
    crate::dictionary_management::entry::DicdataElement::with_cid(
        word,
        ruby,
        cid,
        mid,
        value,
        0.0,
        crate::dictionary_management::entry::DicdataElementMetadata::EMPTY,
    )
}

pub(crate) fn element_from_ruby(
    ruby: impl Into<String>,
    cid: i64,
    mid: i64,
    value: crate::PValue,
) -> crate::dictionary_management::entry::DicdataElement {
    crate::dictionary_management::entry::DicdataElement::from_ruby(
        ruby,
        cid,
        mid,
        value,
        0.0,
        crate::dictionary_management::entry::DicdataElementMetadata::EMPTY,
    )
}

#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外の添字で停止する。同じ入力で同じく panic にする"
)]
pub(crate) fn slice_or_trap<T>(slice: &[T], from: usize, to: usize) -> &[T] {
    &slice[from..to]
}
