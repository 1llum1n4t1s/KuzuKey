//! ConverterAPI 内の共通の小さな補助（Swift の標準ライブラリ・swift-algorithms の挙動を合わせる）。

use std::cmp::Ordering;

use swift_utils::{Character, characters, nfc};

/// `String.count`（書記素の個数）
pub(crate) fn count_of(string: &str) -> usize {
    characters(string).len()
}

/// `a == b`（`String` は正規等価）
pub(crate) fn same_string(a: &str, b: &str) -> bool {
    a == b || nfc(a) == nfc(b)
}

/// `Dictionary` / `Set` のキー（`String` の `==`・ハッシュは正規等価なので NFC にそろえる）
pub(crate) fn key_of(string: &str) -> String {
    nfc(string).into_owned()
}

pub(crate) fn join(chars: &[Character]) -> String {
    chars.iter().map(Character::as_str).collect()
}

/// `String.hasPrefix(_:)`（`Character` 単位の比較）
pub(crate) fn has_prefix_string(string: &str, prefix: &str) -> bool {
    let prefix_chars = characters(prefix);
    let chars = characters(string);
    chars.len() >= prefix_chars.len() && chars.iter().zip(prefix_chars.iter()).all(|(a, b)| a == b)
}

/// `String.hasSuffix(_:)`（`Character` 単位の比較）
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

/// `String.dropFirst(_:)`
pub(crate) fn drop_first(string: &str, count: usize) -> String {
    let chars = characters(string);
    chars
        .get(count.min(chars.len())..)
        .map(join)
        .unwrap_or_default()
}

/// `String.dropLast(_:)`
pub(crate) fn drop_last(string: &str, count: usize) -> String {
    let chars = characters(string);
    chars
        .get(..chars.len().saturating_sub(count))
        .map(join)
        .unwrap_or_default()
}

/// `String.prefix(_:)`
pub(crate) fn prefix_string(string: &str, count: usize) -> String {
    let chars = characters(string);
    chars
        .get(..count.min(chars.len()))
        .map(join)
        .unwrap_or_default()
}

/// `String.suffix(_:)`
pub(crate) fn suffix_string(string: &str, count: usize) -> String {
    let chars = characters(string);
    chars
        .get(chars.len().saturating_sub(count)..)
        .map(join)
        .unwrap_or_default()
}

/// Swift の `sort(by: areInIncreasingOrder)`（安定ソート）。`less` だけから順序を作る。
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

/// `sorted(by:)`
pub(crate) fn sorted_by_less<T: Clone>(items: &[T], less: impl FnMut(&T, &T) -> bool) -> Vec<T> {
    let mut result = items.to_vec();
    sort_by_less(&mut result, less);
    result
}

/// swift-algorithms の `min(count:sortedBy:)`。
/// 同順位は元の並びを保つので、安定ソートの先頭 `count` 件と同じ（`MinMax.swift` の実装で確認）。
#[expect(
    clippy::expect_used,
    reason = "swift-algorithms の precondition(count >= 0) は負で停止する"
)]
pub(crate) fn min_count<T>(
    items: impl IntoIterator<Item = T>,
    count: isize,
    less: impl FnMut(&T, &T) -> bool,
) -> Vec<T> {
    // INFALLIBLE: 負の件数は swift-algorithms の precondition で停止する。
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

/// `Sequence.max(by:)`: 最大が複数あるときは最初のもの。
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

/// 範囲外・nil で停止する所（Swift の trap）。
#[expect(
    clippy::expect_used,
    reason = "Swift の強制アンラップ `!` は nil で停止する"
)]
pub(crate) fn unwrap_or_trap<T>(value: Option<T>) -> T {
    // INFALLIBLE: 呼び出し元の条件から nil にならない。nil なら Swift も停止する。
    value.expect("Unexpectedly found nil while unwrapping an Optional value")
}

/// `&slice[index]`（範囲外は停止）。
#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外の添字で停止する。同じ入力で同じく panic にする"
)]
pub(crate) fn at_ref<T>(slice: &[T], index: usize) -> &T {
    // INFALLIBLE: 正しい状態では範囲内。範囲外なら Swift も停止する。
    &slice[index]
}

/// `isize` を `usize` にする（負なら停止）。
#[expect(clippy::expect_used, reason = "Swift の配列は負の添字で停止する")]
pub(crate) fn to_index(value: isize) -> usize {
    // INFALLIBLE: 負のとき Swift も停止する。
    usize::try_from(value).expect("Negative array index")
}

/// 件数（`usize`）を `isize` にする（収まらないことはない）。
pub(crate) fn to_isize(value: usize) -> isize {
    isize::try_from(value).unwrap_or(isize::MAX)
}

/// `split(separator: Character, omittingEmptySubsequences:)`（`Character` 単位。区切りが 1 文字でないときは何も区切らない）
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

/// `Character.isNumber && Character.isASCII`（ASCII の数字 1 文字）
pub(crate) fn is_ascii_digit_character(character: &Character) -> bool {
    let bytes = character.as_str().as_bytes();
    matches!(bytes, [b'0'..=b'9'])
}

/// `Int(_:)`（10 進。符号 `+`/`-` を 1 つ許し、空・空白・桁あふれは nil）
pub(crate) fn parse_int(string: &str) -> Option<i64> {
    string.parse::<i64>().ok()
}

/// `Int(_:)`（`isize`）
pub(crate) fn parse_isize(string: &str) -> Option<isize> {
    string.parse::<isize>().ok()
}

/// `Int(_:radix: 16)`
pub(crate) fn parse_int_radix16(string: &str) -> Option<i64> {
    i64::from_str_radix(string, 16).ok()
}

/// 足し算（桁あふれは Swift と同じく停止）
#[expect(clippy::expect_used, reason = "Swift の `+` は桁あふれで停止する")]
pub(crate) fn add_or_trap(lhs: i64, rhs: i64) -> i64 {
    // INFALLIBLE: 桁あふれのとき Swift も停止する。
    lhs.checked_add(rhs).expect("Arithmetic operation overflow")
}

/// 掛け算（桁あふれは Swift と同じく停止）
#[expect(clippy::expect_used, reason = "Swift の `*` は桁あふれで停止する")]
pub(crate) fn mul_or_trap(lhs: i64, rhs: i64) -> i64 {
    // INFALLIBLE: 桁あふれのとき Swift も停止する。
    lhs.checked_mul(rhs).expect("Arithmetic operation overflow")
}

/// `DicdataElement(word:ruby:cid:mid:value:)`（`adjust` は 0、`metadata` は空）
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

/// `DicdataElement(ruby:cid:mid:value:)`（`word` は `ruby` と同じ）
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

/// `slice[from..<to]`（範囲外は停止）
#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外の添字で停止する。同じ入力で同じく panic にする"
)]
pub(crate) fn slice_or_trap<T>(slice: &[T], from: usize, to: usize) -> &[T] {
    // INFALLIBLE: 範囲外なら Swift も停止する。
    &slice[from..to]
}
