//! `ConverterAPI/SpecialConversion/CalendarCandidate.swift`

use swift_utils::{StringUtils, characters};

use super::super::util::{
    add_or_trap, drop_first, drop_last, element, has_prefix_string, has_suffix_string, parse_int,
    prefix_string, same_string, to_isize,
};
use super::super::{Candidate, KanaKanjiConverter};
use crate::dictionary_management::entry::{CIDData, MIDData};
use crate::input_management::ComposingCount;
use crate::input_management::ComposingText;

impl KanaKanjiConverter {
    /// `toSeirekiCandidates(_:)`: 和暦で書かれた入力を西暦に変換した結果を返す関数。
    #[must_use]
    pub fn to_seireki_candidates(&self, input_data: &ComposingText) -> Vec<Candidate> {
        let string = input_data.convert_target().to_katakana();
        match Self::to_seireki(&string) {
            Some(result) => vec![Candidate::simple(
                result.clone(),
                -15.0,
                ComposingCount::InputCount(to_isize(input_data.input().len())),
                MIDData::一般.mid(),
                vec![element(
                    result,
                    string,
                    CIDData::固有名詞.cid(),
                    MIDData::一般.mid(),
                    -15.0,
                )],
            )],
            None => Vec::new(),
        }
    }

    /// `toSeireki(_:)`
    fn to_seireki(string: &str) -> Option<String> {
        let katakana_string_count = characters(string).len();
        if same_string(string, "メイジガンネン") {
            return Some("1868年".to_owned());
        }
        if same_string(string, "タイショウガンネン") {
            return Some("1912年".to_owned());
        }
        if same_string(string, "ショウワガンネン") {
            return Some("1926年".to_owned());
        }
        if same_string(string, "ヘイセイガンネン") {
            return Some("1989年".to_owned());
        }
        if same_string(string, "レイワガンネン") {
            return Some("2019年".to_owned());
        }
        // ネンをdropする
        if !has_suffix_string(string, "ネン") {
            return None;
        }
        let string = drop_last(string, 2);
        // (元号の読み, 読みの長さ, 足す値, 入力全体の長さの候補 2 つ)
        let eras: [(&str, usize, i64, [usize; 2]); 5] = [
            ("ショウワ", 4, 1925, [8, 7]),
            ("ヘイセイ", 4, 1988, [8, 7]),
            ("レイワ", 3, 2018, [7, 6]),
            ("メイジ", 3, 1867, [7, 6]),
            ("タイショウ", 5, 1911, [9, 8]),
        ];
        for (reading, reading_count, offset, counts) in eras {
            if has_prefix_string(&string, reading) {
                // 元号をdropする。残るは数値部分のみ
                let rest = drop_first(&string, reading_count);
                for count in counts {
                    if katakana_string_count == count
                        && let Some(year) = parse_int(&rest)
                    {
                        return Some(format!("{}年", add_or_trap(year, offset)));
                    }
                }
                return None;
            }
        }
        None
    }

    /// `toWarekiCandidates(_:)`: 西暦で書かれた入力を和暦に変換する関数
    #[must_use]
    pub fn to_wareki_candidates(&self, input_data: &ComposingText) -> Vec<Candidate> {
        let string = input_data.convert_target().to_katakana();
        let count = to_isize(input_data.input().len());

        let make = |text: &str, value: crate::PValue| {
            Candidate::simple(
                text,
                value,
                ComposingCount::InputCount(count),
                MIDData::年.mid(),
                vec![element(
                    text,
                    string.clone(),
                    CIDData::一般名詞.cid(),
                    MIDData::年.mid(),
                    value,
                )],
            )
        };
        let make_result0 = |text: &str| make(text, -18.0);
        let make_result1 = |text: &str| make(text, -19.0);

        let Some(seireki) = parse_int(&prefix_string(&string, 4)) else {
            return Vec::new();
        };
        if !has_suffix_string(&string, "ネン") {
            return Vec::new();
        }
        if seireki == 1989 {
            return vec![make_result0("平成元年"), make_result1("昭和64年")];
        }
        if seireki == 2019 {
            return vec![make_result0("令和元年"), make_result1("平成31年")];
        }
        if seireki == 1926 {
            return vec![make_result0("昭和元年"), make_result1("大正15年")];
        }
        if seireki == 1912 {
            return vec![make_result0("大正元年"), make_result1("明治45年")];
        }
        if seireki == 1868 {
            return vec![make_result0("明治元年"), make_result1("慶應4年")];
        }
        if (1990..=2018).contains(&seireki) {
            return vec![make_result0(&format!("平成{}年", seireki - 1988))];
        }
        if (1927..=1988).contains(&seireki) {
            return vec![make_result0(&format!("昭和{}年", seireki - 1925))];
        }
        if (1869..=1911).contains(&seireki) {
            return vec![make_result0(&format!("明治{}年", seireki - 1867))];
        }
        if (1912..=1926).contains(&seireki) {
            return vec![make_result0(&format!("大正{}年", seireki - 1911))];
        }
        if 2020 <= seireki {
            return vec![make_result0(&format!("令和{}年", seireki - 2018))];
        }
        Vec::new()
    }
}
