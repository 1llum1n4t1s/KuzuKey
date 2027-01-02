use unicode_normalization::char::{canonical_combining_class, decompose_canonical};

use crate::swift_unicode::is_replace_stop;

pub trait StringUtils {
    fn only_roman_alphabet_or_number(&self) -> bool;
    fn only_roman_alphabet(&self) -> bool;
    fn is_english_dictionary_prefix(&self) -> bool;
    fn is_english_dictionary_word(&self) -> bool;
    fn contains_roman_alphabet(&self) -> bool;
    fn is_english_sentence(&self) -> bool;
    fn is_kana(&self) -> bool;
    fn to_katakana(&self) -> String;
    fn to_hiragana(&self) -> String;
    fn template_data_specific_escaped(&self) -> String;
    fn template_data_specific_unescaped(&self) -> String;
}

fn is_english_sentence_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            '\n' | ' '
                | '!'
                | '\''
                | '_'
                | '<'
                | '>'
                | '['
                | ']'
                | '{'
                | '}'
                | '*'
                | '@'
                | '`'
                | '^'
                | '|'
                | '~'
                | '='
                | '"'
                | '#'
                | '$'
                | '%'
                | '&'
                | '+'
                | '('
                | ')'
                | ','
                | '-'
                | '.'
                | '/'
                | ':'
                | ';'
                | '?'
                | '\u{2019}'
                | '\\'
        )
}

fn is_english_dictionary_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            '-' | '\'' | '\u{2019}' | '&' | '.' | '!' | '?' | ',' | ':' | ';' | '=' | ' '
        )
}

fn decompose_hangul(c: char) -> Option<Vec<char>> {
    const S_BASE: u32 = 0xAC00;
    const T_COUNT: u32 = 28;
    const N_COUNT: u32 = 21 * T_COUNT;
    let index = u32::from(c)
        .checked_sub(S_BASE)
        .filter(|&i| i < 19 * N_COUNT)?;
    let parts = [
        0x1100 + index / N_COUNT,
        0x1161 + (index % N_COUNT) / T_COUNT,
        0x11A7 + index % T_COUNT,
    ];
    let used = if index % T_COUNT == 0 { 2 } else { 3 };
    parts
        .get(..used)?
        .iter()
        .map(|&v| char::from_u32(v))
        .collect()
}

fn hangul_continues(prev: char, next: char) -> bool {
    #[derive(PartialEq)]
    enum Kind {
        L,
        V,
        T,
        Lv,
        Lvt,
    }
    let kind = |c: char| match u32::from(c) {
        0x1100..=0x115F | 0xA960..=0xA97C => Some(Kind::L),
        0x1160..=0x11A7 | 0xD7B0..=0xD7C6 => Some(Kind::V),
        0x11A8..=0x11FF | 0xD7CB..=0xD7FB => Some(Kind::T),
        v @ 0xAC00..=0xD7A3 => Some(if (v - 0xAC00) % 28 == 0 {
            Kind::Lv
        } else {
            Kind::Lvt
        }),
        _ => None,
    };
    matches!(
        (kind(prev), kind(next)),
        (
            Some(Kind::L),
            Some(Kind::L | Kind::V | Kind::Lv | Kind::Lvt)
        ) | (Some(Kind::Lv | Kind::V), Some(Kind::V | Kind::T))
            | (Some(Kind::Lvt | Kind::T), Some(Kind::T))
    )
}

fn stops_replacement(originals: &[char], last: usize) -> bool {
    let next = originals.get(last + 1).copied();
    let prev = originals.get(last).copied();
    next.is_some_and(is_replace_stop)
        || matches!((prev, next), (Some(p), Some(n)) if hangul_continues(p, n))
}

fn decompose_with_origin(text: &str) -> (Vec<char>, Vec<usize>) {
    let mut scalars: Vec<(char, usize)> = Vec::with_capacity(text.len());
    for (i, c) in text.chars().enumerate() {
        if let Some(parts) = decompose_hangul(c) {
            scalars.extend(parts.into_iter().map(|d| (d, i)));
        } else {
            decompose_canonical(c, |d| scalars.push((d, i)));
        }
    }
    let mut start = 0;
    while start < scalars.len() {
        let is_mark = |&(c, _): &(char, usize)| canonical_combining_class(c) != 0;
        if scalars.get(start).is_some_and(is_mark) {
            let mut end = start;
            while scalars.get(end).is_some_and(is_mark) {
                end += 1;
            }
            if let Some(run) = scalars.get_mut(start..end) {
                run.sort_by_key(|&(c, _)| canonical_combining_class(c));
            }
            start = end;
        } else {
            start += 1;
        }
    }
    scalars.into_iter().unzip()
}

#[must_use]
pub fn replacing_occurrences(text: &str, target: &str, replacement: &str) -> String {
    if target.is_empty() {
        return text.to_string();
    }
    let originals: Vec<char> = text.chars().collect();
    let (hay, origin) = decompose_with_origin(text);
    let (needle, _) = decompose_with_origin(target);
    let n = needle.len();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut pos = 0;
    while pos + n <= hay.len() {
        let matched = hay.get(pos..pos + n) == Some(needle.as_slice());
        let span = if matched {
            origin_span(&origin, pos, n)
        } else {
            None
        };
        match span {
            Some((first, last)) if !stops_replacement(&originals, last) => {
                spans.push((first, last));
                pos += n;
            }
            _ => pos += 1,
        }
    }
    let mut result = String::with_capacity(text.len());
    let mut next = 0;
    for (first, last) in spans {
        result.extend(originals.get(next..first).unwrap_or_default());
        result.push_str(replacement);
        next = last + 1;
    }
    result.extend(originals.get(next..).unwrap_or_default());
    result
}

fn origin_span(origin: &[usize], pos: usize, n: usize) -> Option<(usize, usize)> {
    let inside = origin.get(pos..pos + n)?;
    let first = *inside.iter().min()?;
    let last = *inside.iter().max()?;
    let outside_overlaps = origin
        .iter()
        .enumerate()
        .any(|(i, &o)| (i < pos || i >= pos + n) && (first..=last).contains(&o));
    let covers = (first..=last).all(|o| inside.contains(&o));
    (!outside_overlaps && covers).then_some((first, last))
}

impl StringUtils for str {
    fn only_roman_alphabet_or_number(&self) -> bool {
        !self.is_empty() && self.chars().all(|c| c.is_ascii_alphanumeric())
    }

    fn only_roman_alphabet(&self) -> bool {
        !self.is_empty() && self.bytes().all(|b| b.is_ascii_alphabetic())
    }

    fn is_english_dictionary_prefix(&self) -> bool {
        !self.is_empty() && self.chars().all(is_english_dictionary_char)
    }

    fn is_english_dictionary_word(&self) -> bool {
        self.is_english_dictionary_prefix() && self.contains_roman_alphabet()
    }

    fn contains_roman_alphabet(&self) -> bool {
        self.bytes().any(|b| b.is_ascii_alphabetic())
    }

    fn is_english_sentence(&self) -> bool {
        !self.is_empty() && self.chars().all(is_english_sentence_char)
    }

    fn is_kana(&self) -> bool {
        !self.is_empty()
            && self
                .chars()
                .all(|c| matches!(u32::from(c), 0x3041..=0x3096 | 0x30A1..=0x30F6))
    }

    fn to_katakana(&self) -> String {
        self.chars()
            .map(|c| match u32::from(c) {
                v @ 0x3041..=0x3096 => char::from_u32(v + 96).unwrap_or(c),
                _ => c,
            })
            .collect()
    }

    fn to_hiragana(&self) -> String {
        self.chars()
            .map(|c| match u32::from(c) {
                v @ 0x30A1..=0x30F6 => char::from_u32(v - 96).unwrap_or(c),
                _ => c,
            })
            .collect()
    }

    fn template_data_specific_escaped(&self) -> String {
        let mut result = replacing_occurrences(self, "\\", "\\b");
        result = replacing_occurrences(&result, "\0", "\\0");
        result = replacing_occurrences(&result, "\n", "\\n");
        result = replacing_occurrences(&result, "\t", "\\t");
        result = replacing_occurrences(&result, ",", "\\c");
        result = replacing_occurrences(&result, " ", "\\s");
        result = replacing_occurrences(&result, "\"", "\\d");
        result
    }

    fn template_data_specific_unescaped(&self) -> String {
        let mut result = replacing_occurrences(self, "\\d", "\"");
        result = replacing_occurrences(&result, "\\s", " ");
        result = replacing_occurrences(&result, "\\c", ",");
        result = replacing_occurrences(&result, "\\t", "\t");
        result = replacing_occurrences(&result, "\\n", "\n");
        result = replacing_occurrences(&result, "\\0", "\0");
        result = replacing_occurrences(&result, "\\b", "\\");
        result
    }
}

#[cfg(test)]
mod tests {
    use super::replacing_occurrences;

    #[test]
    fn replaces_all_non_overlapping_occurrences() {
        assert_eq!(replacing_occurrences("a,b,c", ",", "\\c"), "a\\cb\\cc");
        assert_eq!(replacing_occurrences("aaa", "aa", "b"), "ba");
        assert_eq!(replacing_occurrences("abc", "", "x"), "abc");
        assert_eq!(replacing_occurrences("", ",", "x"), "");
    }

    #[test]
    fn match_followed_by_combining_mark_is_not_replaced() {
        assert_eq!(replacing_occurrences(",\u{301}", ",", "x"), ",\u{301}");
        assert_eq!(replacing_occurrences(",,\u{301}", ",", "x"), "x,\u{301}");
        assert_eq!(replacing_occurrences("\u{301},", ",", "x"), "\u{301}x");
        assert_eq!(replacing_occurrences(",\u{200D}", ",", "x"), "x\u{200D}");
        assert_eq!(replacing_occurrences(",\u{903}", ",", "x"), "x\u{903}");
        assert_eq!(replacing_occurrences("a\r\nb", "\n", "\\n"), "a\r\\nb");
    }
}
