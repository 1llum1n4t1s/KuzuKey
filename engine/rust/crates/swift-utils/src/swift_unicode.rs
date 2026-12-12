//! Swift 6.4.3 の Unicode 判定・変換を、全スカラーの実測表（`swift_unicode_tables.rs`）で引く。
//!
//! Rust 標準ライブラリの Unicode データの版が Swift と違っても、同じ結果になるようにする。

use crate::swift_unicode_tables as t;

fn in_ranges(ranges: &[(u32, u32)], value: u32) -> bool {
    ranges
        .binary_search_by(|&(lo, hi)| {
            if value < lo {
                std::cmp::Ordering::Greater
            } else if value > hi {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

fn mapping(map: &'static [(u32, &'static str)], c: char) -> Option<&'static str> {
    map.binary_search_by_key(&u32::from(c), |&(k, _)| k)
        .ok()
        .and_then(|i| map.get(i))
        .map(|&(_, v)| v)
}

/// 1 スカラーの `Character.isLowercase`。
#[must_use]
pub fn is_lowercase_scalar(c: char) -> bool {
    in_ranges(&t::LOWERCASE, u32::from(c))
}

/// 1 スカラーの `Character.isUppercase`。
#[must_use]
pub fn is_uppercase_scalar(c: char) -> bool {
    in_ranges(&t::UPPERCASE, u32::from(c))
}

/// 1 スカラーの `String.lowercased()`（スカラー単位の `lowercaseMapping`。語末シグマの規則は無い）。
pub fn push_lowercased(c: char, out: &mut String) {
    match mapping(&t::LOWERCASE_MAP, c) {
        Some(s) => out.push_str(s),
        None => out.push(c),
    }
}

/// 1 スカラーの `String.uppercased()`（スカラー単位の `uppercaseMapping`）。
pub fn push_uppercased(c: char, out: &mut String) {
    match mapping(&t::UPPERCASE_MAP, c) {
        Some(s) => out.push_str(s),
        None => out.push(c),
    }
}

/// ICU の正規表現 `\p{L}`
#[must_use]
pub fn icu_is_letter(c: char) -> bool {
    in_ranges(&t::ICU_LETTER, u32::from(c))
}

/// ICU の正規表現 `\p{N}`
#[must_use]
pub fn icu_is_number(c: char) -> bool {
    in_ranges(&t::ICU_NUMBER, u32::from(c))
}

/// ICU の正規表現 `\p{Z}`
#[must_use]
pub fn icu_is_separator(c: char) -> bool {
    in_ranges(&t::ICU_SEPARATOR, u32::from(c))
}

/// ICU の正規表現 `\s`
#[must_use]
pub fn icu_is_space(c: char) -> bool {
    in_ranges(&t::ICU_SPACE, u32::from(c))
}

/// 直後に有ると `replacingOccurrences` の一致を止める（一致の終わりを書記素の途中とみなす）スカラーか。
#[must_use]
pub fn is_replace_stop(c: char) -> bool {
    in_ranges(&t::REPLACE_STOP, u32::from(c))
}
