//! Emoji and other signs by what Unicode calls them in Japanese (寿司 🍣, 矢印 →, 平方根 √): what a segment's candidates
//! also offer (`Engine::span_candidates`) when the segment can be spelled as one of a sign's keywords.
//!
//! The keywords are the names and keywords of Unicode CLDR's annotations (common/annotations/ja.xml, and for the emoji it
//! leaves out common/annotationsDerived/ja.xml), but for the ones nobody types (家族: 男性、女の子); a flag's has the region's
//! name instead (旗: ガーナ, ガーナ). They are words as people write them, not readings: the lattice says what a reading can
//! spell (すし: 寿司), so a sign is found by walking the lattice's paths over the span that spell a keyword (`Keywords`),
//! and which of several keywords comes first (かみ: 紙, 髪) is the model's to say.
//!
//! But a word is spelled from more readings than it is read as when it names a sign: the dictionary has 上 under かみ and
//! じょう as well as うえ. So where the dictionary has a keyword under a reading that Mozc reads one of its signs as (its
//! src/data/emoji/emoji_data.tsv and src/data/symbol/symbol.tsv), the keyword has all that Mozc reads its signs as, and a
//! span with another reading does not spell it (`Keywords::is_read_as`): 上 has うえ, so かみ offers 📜 and 💇 but not
//! ⬆️. A keyword without readings is spelled from any reading, and one in kana from itself too.
//!
//! Like the single kanji (`single_kanji`), the signs stay out of the lattice: the pruner was trained without them, and
//! neither whole sentences nor live conversion should turn a word into a picture by itself.
//!
//! The table (`data/signs.tsv`) has a keyword as `normalized` on each line, a tab and its signs separated by spaces, the
//! best first (those of that name, then those with it as another keyword), and if it has readings, a tab and those
//! separated by spaces; the lines are sorted by keyword.
//! `data/emoji_versions.tsv` has every emoji under the Unicode Emoji version that added it, so that those a system's font
//! cannot draw are left out (`EngineConfig::emoji`). mitsume-tools' `mitsume-signs` makes both; the sources and the
//! license are in `data/signs.LICENSE`.
//!
//! Emoji are written with U+FE0F where Unicode's emoji-test.txt has it (❤️), and so are the old signs that Japanese
//! fonts also have a plain glyph for (⭐️, ❗️), which it writes without. Emoji with a skin tone are not offered.

use std::sync::OnceLock;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::lexicon::kata_to_hira;

/// A version of Unicode Emoji (E15.1 is `Version(15, 1)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u8, pub u8);

impl Version {
    /// Older than every emoji: no sign is offered.
    pub const NONE: Version = Version(0, 0);
    /// Newer than every emoji.
    pub const ALL: Version = Version(u8::MAX, u8::MAX);
}

const TEXT_STYLE: char = '\u{FE0E}';
const EMOJI_STYLE: char = '\u{FE0F}';

/// A keyword of the table.
#[derive(Debug, Clone, Copy)]
struct Row {
    keyword: &'static str,
    /// Separated by spaces, the best first.
    signs: &'static str,
    /// What it is read as, separated by spaces and sorted; empty where the dictionary has it under nothing that Mozc reads
    /// its signs as.
    readings: &'static str,
}

/// The keywords with their signs and readings, sorted by keyword.
fn table() -> &'static [Row] {
    static TABLE: OnceLock<Vec<Row>> = OnceLock::new();
    TABLE.get_or_init(|| include_str!("../data/signs.tsv").lines().filter_map(|line| {
        let mut fields = line.split('\t');
        Some(Row { keyword: fields.next()?, signs: fields.next()?, readings: fields.next().unwrap_or("") })
    }).collect())
}

/// Every emoji's version.
fn versions() -> &'static FxHashMap<&'static str, Version> {
    static VERSIONS: OnceLock<FxHashMap<&str, Version>> = OnceLock::new();
    VERSIONS.get_or_init(|| {
        let mut versions = FxHashMap::default();
        for (version, emoji) in include_str!("../data/emoji_versions.tsv").lines().filter_map(|line| line.split_once('\t')) {
            let Some((major, minor)) = version.split_once('.') else { continue };
            let (Ok(major), Ok(minor)) = (major.parse(), minor.parse()) else { continue };
            versions.extend(emoji.split(' ').map(|emoji| (emoji, Version(major, minor))));
        }
        versions
    })
}

/// `text` without the variation selectors: ❤ and ❤️ are the same emoji.
pub(crate) fn plain(text: &str) -> String {
    text.chars().filter(|&c| c != EMOJI_STYLE && c != TEXT_STYLE).collect()
}

/// `text` as keywords are compared: katakana as hiragana, full-width letters, digits and symbols as ASCII, letters in
/// lower case, ～ as 〜, and without spaces and ・.
pub fn normalized(text: &str) -> String {
    text.chars().filter(|&c| !c.is_whitespace() && c != '・').map(folded).collect()
}

/// `text` as readings are compared: as `normalized`, but with ・, which is typed for itself and for / (➗ is read ・).
pub fn normalized_reading(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).map(folded).collect()
}

fn folded(c: char) -> char {
    match c {
        '～' => '〜',
        '！'..='｝' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c).to_ascii_lowercase(),
        c => kata_to_hira(c).to_ascii_lowercase(),
    }
}

/// The version of Unicode Emoji that added `text`, if it is one emoji as the tables write it (❤️, not the sign ❤).
pub fn version(text: &str) -> Option<Version> {
    versions().get(text).copied()
}

/// Whether `text` is one of the signs, an emoji or not.
pub fn is_sign(text: &str) -> bool {
    static SIGNS: OnceLock<FxHashSet<&str>> = OnceLock::new();
    SIGNS.get_or_init(|| table().iter().flat_map(|row| row.signs.split(' ')).collect()).contains(text)
}

/// Whether `text` is one of the signs written either way, with its variation selector or without (`plain`): ↕ is ↕️,
/// as the dictionaries have the one and the table the other.
pub fn is_sign_either_way(text: &str) -> bool {
    static PLAIN: OnceLock<FxHashSet<String>> = OnceLock::new();
    PLAIN.get_or_init(|| table().iter().flat_map(|row| row.signs.split(' ')).map(plain).collect()).contains(&plain(text))
}

/// The keywords that begin with a text, as it is spelled piece by piece: what is left of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Keywords {
    first: usize,
    end: usize,
    /// The text's length in bytes.
    length: usize,
}

impl Keywords {
    pub fn all() -> Keywords {
        Keywords { first: 0, end: table().len(), length: 0 }
    }

    /// Those that go on with `text` (as `normalized`), if any does.
    pub fn then(self, text: &str) -> Option<Keywords> {
        let rest = |row: &Row| &row.keyword.as_bytes()[self.length..];
        let keywords = &table()[self.first..self.end];
        let first = keywords.partition_point(|row| rest(row) < text.as_bytes());
        let count = keywords[first..].partition_point(|row| rest(row).starts_with(text.as_bytes()));
        let first = self.first + first;
        (count > 0).then_some(Keywords { first, end: first + count, length: self.length + text.len() })
    }

    /// The keyword that is the text itself, if it is one.
    fn row(self) -> Option<Row> {
        table()[self.first..self.end].first().filter(|row| row.keyword.len() == self.length).copied()
    }

    /// Whether the text is a keyword itself.
    pub fn is_whole(self) -> bool {
        self.row().is_some()
    }

    /// The signs of the keyword that is the text, if it is one, the best first: the emoji up to Unicode Emoji `newest`,
    /// and, but for `Version::NONE`, those that are no emoji.
    pub fn signs(self, newest: Version) -> impl Iterator<Item = &'static str> {
        self.row().filter(|_| newest != Version::NONE).into_iter().flat_map(|row| row.signs.split(' '))
            .filter(move |sign| version(sign).is_none_or(|version| version <= newest))
    }

    /// Whether the keyword that is the text, if it is one, is read as `reading`: as one of its readings
    /// (`normalized_reading`), or as anything if it has none, and as itself (上 is read うえ, but not かみ, which no sign of
    /// it is read as).
    pub fn is_read_as(self, reading: &str) -> bool {
        self.row().is_some_and(|row| {
            let read = normalized_reading(reading);
            row.readings.is_empty() || row.keyword == normalized(reading) || row.readings.split(' ').any(|r| r == read)
        })
    }
}

/// The signs of `keyword` up to Unicode Emoji `newest`, the best first.
pub fn signs(keyword: &str, newest: Version) -> impl Iterator<Item = &'static str> {
    Keywords::all().then(&normalized(keyword)).into_iter().flat_map(move |keywords| keywords.signs(newest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(keyword: &str) -> Vec<&'static str> {
        signs(keyword, Version::ALL).collect()
    }

    #[test]
    fn keywords_list_their_signs() {
        assert_eq!(all("寿司"), ["🍣"]);
        assert_eq!(all("すし"), all("スシ"));
        assert!(all("ハート").contains(&"❤️") && all("矢印").contains(&"→") && all("平方根") == ["√"]);
        assert_eq!(all("ガーナ"), ["🇬🇭"]);
        assert_eq!((all("ＯＫ"), all("トリニダード・トバゴ")), (all("ok"), vec!["🇹🇹"]));
        for keyword in ["", "寿", "寿司を", " "] {
            assert!(all(keyword).is_empty(), "{keyword}");
        }
    }

    #[test]
    fn a_name_comes_before_other_keywords() {
        assert_eq!(all("ねこ")[0], "🐈");
        assert_eq!((all("日本")[0], all("ハート")[0]), ("🇯🇵", "♥️"));
        assert!(all("日本").contains(&"🗾"));
    }

    #[test]
    fn keywords_are_spelled_piece_by_piece() {
        let some = Keywords::all().then("赤い").unwrap();
        assert!(!some.is_whole() && some.signs(Version::ALL).next().is_none());
        assert_eq!(some.then("はーと"), Keywords::all().then("赤いはーと"));
        assert!(some.then("はーと").unwrap().signs(Version::ALL).any(|sign| sign == "❤️"));
        assert_eq!((some.then("寿司"), Keywords::all().then("赤いはーとを")), (None, None));
    }

    #[test]
    fn a_keyword_is_read_as_mozc_reads_its_signs() {
        let read = |keyword: &str, reading: &str| Keywords::all().then(&normalized(keyword)).unwrap().is_read_as(reading);
        assert!(read("上", "うえ") && !read("上", "かみ") && !read("上", "じょう"));
        // ⬆️ is also read きた and やじるし, as 北 and 矢印.
        assert!(all("北").contains(&"⬆️") && read("北", "きた") && !read("北", "ほく") && read("矢印", "やじるし"));
        assert!(read("紙", "かみ") && read("髪", "かみ") && !read("紙", "し"));
        assert!(read("日本", "にほん") && read("日本", "にっぽん"));
        // All that its signs are read as, also those the dictionary does not have it under (- is written for ー).
        assert!(read("-", "ー") && read("-", "まいなす") && !read("-", "はいふん"));
        assert!(read("/", "・") && read("/", "わる") && !read("/", "すらっしゅ"), "・ is something as a reading");
        // One the dictionary has under none of them is read as anything, and one in kana as itself.
        assert!(read("上矢印", "かみやじるし") && read("0", "ぜろ"));
        assert!(read("はーと", "はーと"));
        assert!(!Keywords::all().then("赤い").unwrap().is_read_as("あかい"), "no keyword");
    }

    #[test]
    fn a_version_offers_those_up_to_it() {
        assert_eq!(version("🍣"), Some(Version(0, 6)));
        assert_eq!(version("🫩"), Some(Version(16, 0)));
        assert_eq!((version("❤"), version("寿司"), version("→"), version("")), (None, None, None, None));
        assert!(is_sign("🍣") && is_sign("→") && !is_sign("寿司") && !is_sign("❤") && !is_sign(""));
        assert!(!is_sign("↕") && is_sign("↕\u{FE0F}") && is_sign_either_way("↕") && is_sign_either_way("↕\u{FE0E}"));
        assert!(is_sign_either_way("❤") && is_sign_either_way("🍣") && !is_sign_either_way("寿司") && !is_sign_either_way(""));
        let until = |newest: Version| signs("顔", newest).count();
        assert_eq!(until(Version::NONE), 0);
        assert!(until(Version(0, 6)) > 0 && until(Version(0, 6)) < until(Version(15, 1)));
        assert!(Version(15, 1) < Version(16, 0) && Version(16, 0) < Version::ALL);
        // A sign that is no emoji has no version.
        assert_eq!(signs("平方根", Version(0, 6)).collect::<Vec<_>>(), ["√"]);
        assert_eq!(signs("平方根", Version::NONE).count(), 0);
    }

    #[test]
    fn the_tables_are_sorted_and_repeat_nothing() {
        let table = table();
        assert_eq!(table.len(), include_str!("../data/signs.tsv").lines().count());
        assert!(table.windows(2).all(|w| w[0].keyword < w[1].keyword), "binary search needs the keywords in order");
        for &Row { keyword, readings, .. } in table {
            let signs = all(keyword);
            let unique: FxHashSet<&str> = signs.iter().copied().collect();
            assert!(unique.len() == signs.len() && !signs.is_empty() && !signs.contains(&""), "{keyword}");
            assert_eq!(normalized(keyword), keyword);
            let read: Vec<&str> = readings.split(' ').filter(|_| !readings.is_empty()).collect();
            assert!(read.is_sorted() && read.iter().all(|&r| !r.is_empty() && r != keyword && normalized_reading(r) == r),
                    "{keyword} {read:?}");
        }
        assert!(table.iter().filter(|row| !row.readings.is_empty()).count() > 2000);
        assert!(versions().len() > 1900);
        assert!(versions().keys().all(|emoji| is_sign(emoji)), "every emoji has a keyword");
    }
}
