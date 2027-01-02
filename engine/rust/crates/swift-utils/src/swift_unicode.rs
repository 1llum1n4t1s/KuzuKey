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

#[must_use]
pub fn is_lowercase_scalar(c: char) -> bool {
    in_ranges(&t::LOWERCASE, u32::from(c))
}

#[must_use]
pub fn is_uppercase_scalar(c: char) -> bool {
    in_ranges(&t::UPPERCASE, u32::from(c))
}

pub fn push_lowercased(c: char, out: &mut String) {
    match mapping(&t::LOWERCASE_MAP, c) {
        Some(s) => out.push_str(s),
        None => out.push(c),
    }
}

pub fn push_uppercased(c: char, out: &mut String) {
    match mapping(&t::UPPERCASE_MAP, c) {
        Some(s) => out.push_str(s),
        None => out.push(c),
    }
}

#[must_use]
pub fn icu_is_letter(c: char) -> bool {
    in_ranges(&t::ICU_LETTER, u32::from(c))
}

#[must_use]
pub fn icu_is_number(c: char) -> bool {
    in_ranges(&t::ICU_NUMBER, u32::from(c))
}

#[must_use]
pub fn icu_is_separator(c: char) -> bool {
    in_ranges(&t::ICU_SEPARATOR, u32::from(c))
}

#[must_use]
pub fn icu_is_space(c: char) -> bool {
    in_ranges(&t::ICU_SPACE, u32::from(c))
}

#[must_use]
pub fn is_replace_stop(c: char) -> bool {
    in_ranges(&t::REPLACE_STOP, u32::from(c))
}
