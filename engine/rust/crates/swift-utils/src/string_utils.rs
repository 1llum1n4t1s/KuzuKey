//! `StringUtils.swift`: `StringProtocol` の拡張。
//!
//! Swift の正規表現（ICU）で書かれた判定は、Swift で全 ASCII・主要ブロックを実測して
//! 同じ結果になる文字クラスの判定に置き換えている（`tests/swift_golden.rs`）。

use unicode_normalization::char::{canonical_combining_class, decompose_canonical};

use crate::swift_unicode::is_replace_stop;

/// `StringProtocol` の拡張。`str` に実装する。
pub trait StringUtils {
    /// ローマ字と数字のみかどうか。空文字列は `false`。
    fn only_roman_alphabet_or_number(&self) -> bool;
    /// ローマ字のみかどうか。空文字列は `false`。
    fn only_roman_alphabet(&self) -> bool;
    /// 英語辞書の検索キー。許可文字だけを確認し、記号やスペースの位置・個数は制限しない。
    fn is_english_dictionary_prefix(&self) -> bool;
    /// 登録語は許可文字だけで構成され、英字を 1 文字以上含む。
    fn is_english_dictionary_word(&self) -> bool;
    /// ローマ字を含むかどうか。空文字列は `false`。
    fn contains_roman_alphabet(&self) -> bool;
    /// 英語として許容可能な文字のみで構成されているか。空文字列は `false`。
    fn is_english_sentence(&self) -> bool;
    /// 仮名か。空文字列は `false`。
    fn is_kana(&self) -> bool;
    /// ひらがなをすべてカタカナにした文字列。
    fn to_katakana(&self) -> String;
    /// カタカナをすべてひらがなにした文字列。
    fn to_hiragana(&self) -> String;
    /// テンプレートデータ用のエスケープ（`\` -> `\b`、NUL -> `\0`、改行 -> `\n`、タブ -> `\t`、
    /// `,` -> `\c`、空白 -> `\s`、`"` -> `\d`）。
    fn template_data_specific_escaped(&self) -> String;
    /// `template_data_specific_escaped` の逆変換。
    fn template_data_specific_unescaped(&self) -> String;
}

/// `isEnglishSentence` が許す文字:
/// `[0-9a-zA-Z\n !'_<>\[\]{}*@`^|~="#$%&+(),\-./:;?’\\]`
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

/// `isEnglishDictionaryPrefix` が許す文字。
fn is_english_dictionary_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            '-' | '\'' | '\u{2019}' | '&' | '.' | '!' | '?' | ',' | ':' | ';' | '=' | ' '
        )
}

/// ハングルの音節（U+AC00...U+D7A3）を、初声・中声（・終声）に分ける。`decompose_canonical` は音節を分けない。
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
    // 終声が 0（無し）のときは 2 つだけ。
    let used = if index % T_COUNT == 0 { 2 } else { 3 };
    parts
        .get(..used)?
        .iter()
        .map(|&v| char::from_u32(v))
        .collect()
}

/// ハングル字母の組が書記素の中で続く（`prev` の直後に `next` が来ると 1 つにまとまる）か。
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

/// 一致の直後（`originals[last + 1]`）が置換を止めるか。結合文字などの表と、ハングル字母の続きで止まる。
fn stops_replacement(originals: &[char], last: usize) -> bool {
    let next = originals.get(last + 1).copied();
    let prev = originals.get(last).copied();
    next.is_some_and(is_replace_stop)
        || matches!((prev, next), (Some(p), Some(n)) if hangul_continues(p, n))
}

/// 正準分解したスカラー列。各スカラーが元の何番目のスカラーから来たかを `origin` に持つ。
/// 結合文字の正準順序づけ（ccc の安定整列）も行うので、`unicode_normalization` の NFD と同じ並びになる。
fn decompose_with_origin(text: &str) -> (Vec<char>, Vec<usize>) {
    let mut scalars: Vec<(char, usize)> = Vec::with_capacity(text.len());
    for (i, c) in text.chars().enumerate() {
        if let Some(parts) = decompose_hangul(c) {
            scalars.extend(parts.into_iter().map(|d| (d, i)));
        } else {
            decompose_canonical(c, |d| scalars.push((d, i)));
        }
    }
    // 結合クラスが 0 でない連続区間ごとに、クラスで安定整列する。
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

/// `Foundation` の `replacingOccurrences(of:with:)`。
///
/// Foundation と同じく、正規等価な文字列として一致を探す（`"か\u{3099}"` を `"が"` で探すと見つかり、
/// `"\u{37E}"` を `";"` で、`"\u{212A}"` を `"K"` で探しても見つかる）。実装は、テキストと検索語を正準分解した列で比べ、
/// 一致の始まりと終わりが元のスカラーの境目に当たるものだけを採る（元のスカラーの途中までの一致は採らない）。
/// 一致しなかった部分は元の文字のまま出力する。
///
/// Swift で実測したところ、見つけた位置の直後に結合文字（Extend）が続くとその位置は置換されない
/// （`",\u{301}"` は変わらない）。直前の文字は影響しない。置換した直後からは続けて探す（重ならない）。
///
/// 残る差: 一致の範囲が結合文字の正準順序づけで元のスカラーと入り交じる入力（検索語・テキストの結合文字の並びが
/// 違うとき）は、元のスカラーの連続した範囲として採れるものだけを置換する。そうでない入力は置換しない
/// （`tests/golden/replace.json` の入力では Swift と全件一致）。
#[must_use]
pub fn replacing_occurrences(text: &str, target: &str, replacement: &str) -> String {
    if target.is_empty() {
        return text.to_string();
    }
    let originals: Vec<char> = text.chars().collect();
    let (hay, origin) = decompose_with_origin(text);
    let (needle, _) = decompose_with_origin(target);
    let n = needle.len();
    // 置換する元のスカラーの範囲 [first, last]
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

/// 分解列の `pos..pos + n` が、元のスカラーの連続した範囲をちょうど覆うならその範囲 `(first, last)` を返す。
fn origin_span(origin: &[usize], pos: usize, n: usize) -> Option<(usize, usize)> {
    let inside = origin.get(pos..pos + n)?;
    let first = *inside.iter().min()?;
    let last = *inside.iter().max()?;
    // 範囲の外に、同じ元のスカラーから来た分解後のスカラーが残っていないこと。
    let outside_overlaps = origin
        .iter()
        .enumerate()
        .any(|(i, &o)| (i < pos || i >= pos + n) && (first..=last).contains(&o));
    // 範囲の中は、元のスカラー first..=last をすべて含むこと（途中が抜けていない）。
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
        // カタカナは UTF-16 で常に 1 単位なので、スカラー単位で処理して同じ結果になる。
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
        // Swift（Foundation）で実測した挙動
        assert_eq!(replacing_occurrences(",\u{301}", ",", "x"), ",\u{301}");
        assert_eq!(replacing_occurrences(",,\u{301}", ",", "x"), "x,\u{301}");
        // 直前の文字は影響しない
        assert_eq!(replacing_occurrences("\u{301},", ",", "x"), "\u{301}x");
        // ZWJ と SpacingMark は影響しない
        assert_eq!(replacing_occurrences(",\u{200D}", ",", "x"), "x\u{200D}");
        assert_eq!(replacing_occurrences(",\u{903}", ",", "x"), "x\u{903}");
        // CRLF の LF は置換される
        assert_eq!(replacing_occurrences("a\r\nb", "\n", "\\n"), "a\r\\nb");
    }
}
