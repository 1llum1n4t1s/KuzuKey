//! 言い換え・翻訳できる文章の条件。client と server の両方が確かめるので、ここに置く。

/// 長さの上限。日本語なら 200 文字、英文なら 600 文字に当たる。
pub const MAX_WEIGHT: usize = 600;

/// 文章の長さ。英字は 1 トークンに何文字も入るので、ASCII 以外を 3 倍に数える（UTF-16 の単位）。
fn weight(text: &str) -> usize {
    text.chars()
        .map(|c| if c.is_ascii() { 1 } else { c.len_utf16() * 3 })
        .sum()
}

pub fn fits(text: &str) -> bool {
    weight(text) <= MAX_WEIGHT
}

/// 改行（段落と行の区切り。VT は Word の行の区切り）。
pub fn is_break(c: char) -> bool {
    matches!(
        c,
        '\r' | '\n' | '\u{000B}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

/// 行数の上限（空行は数えない）。1 行ずつ生成するので、短い行が多いと server の期限を過ぎる。
const MAX_LINES: usize = 40;

/// 言い換え・翻訳できる文章か。改行と、行の前後の空白やタブは含んでよい。
pub fn is_rewritable(text: &str) -> bool {
    let excluded = |c: char| c.is_control() || matches!(c, '\u{FFFC}' | '\u{FFFD}');
    fits(text)
        && (1..=MAX_LINES).contains(
            &text
                .split(is_break)
                .filter(|line| !line.trim().is_empty())
                .count(),
        )
        && text
            .split(is_break)
            .all(|line| !line.trim().contains(excluded))
}

/// かな・漢字か。
pub fn is_japanese(c: char) -> bool {
    is_kana(c)
        || matches!(c,
            '\u{3005}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{20000}'..='\u{3FFFF}')
}

fn is_kana(c: char) -> bool {
    matches!(c,
        '\u{3041}'..='\u{309F}'
        | '\u{30A1}'..='\u{30FA}'
        | '\u{30FC}'..='\u{30FF}'
        | '\u{FF66}'..='\u{FF9F}')
}

/// かな・漢字を 1 字以上含むか。含めば設定の言語へ、含まなければ日本語へ翻訳する。
pub fn has_japanese(text: &str) -> bool {
    text.chars().any(is_japanese)
}

pub fn has_kana(text: &str) -> bool {
    text.chars().any(is_kana)
}

/// 英文のように、英字だけの語が 3 つ以上並ぶか（URL や識別子、短い名前を除く）。
pub fn is_prose(text: &str) -> bool {
    let is_word = |word: &&str| {
        let word = word.trim_matches(|c: char| c.is_ascii_punctuation());
        !word.is_empty()
            && word
                .chars()
                .all(|c| c.is_alphabetic() || matches!(c, '\'' | '’' | '-'))
    };
    text.split_whitespace().filter(is_word).count() >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_depends_on_the_letters() {
        assert!(fits(&"あ".repeat(200)) && !fits(&"あ".repeat(201)));
        assert!(fits(&"a".repeat(600)) && !fits(&"a".repeat(601)));
        assert!(!fits(&"𠮟".repeat(101)));
    }

    #[test]
    fn lines_are_allowed_but_not_objects() {
        for text in ["一行目\r\n\t二行目\r", "a\u{B}b\u{2028}c", " あ "] {
            assert!(is_rewritable(text), "{text:?}");
        }
        for text in ["", " \r\n ", "a\tb", "画像\u{FFFC}", "表\u{7}\r"] {
            assert!(!is_rewritable(text), "{text:?}");
        }
        assert!(is_rewritable(&"あ\n\n".repeat(40)) && !is_rewritable(&"あ\n".repeat(41)));
    }

    #[test]
    fn prose_is_not_a_url_or_a_name() {
        assert!(is_prose("I don't know."));
        for text in ["https://example.com/a b", "New York", "a1 b2 c3 d4", ""] {
            assert!(!is_prose(text), "{text}");
        }
    }
}
