//! Swift 6.4.3（Windows）で実測した値との照合。
//! `tests/golden/swift_utils.json` は、元の SwiftUtils のソースをそのまま使う実測用パッケージが
//! 書き出したもの（入力の文字列と、元の関数の戻り値）。
#![expect(
    clippy::unwrap_used,
    reason = "テストの補助関数。固定の入力・同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use serde::Deserialize;
use swift_utils::number_description::{double_description, float_description};
use swift_utils::{Character, CharacterUtils, StringUtils};

#[derive(Deserialize)]
struct Golden {
    /// `[入力, 真偽 7 個, toKatakana, toHiragana, escaped, unescaped]`
    strings: Vec<Vec<String>>,
    /// `[入力, 真偽 5 個, kogaki, ogaki, dakuten, mudakuten, handakuten, muhandakuten, requestChange, toKatakana, toHiragana, uppercased, lowercased]`
    chars: Vec<Vec<String>>,
    /// `[ビット列, description]`
    f32: Vec<Vec<String>>,
    f64: Vec<Vec<String>>,
}

fn golden() -> Golden {
    serde_json::from_str(include_str!("golden/swift_utils.json")).unwrap()
}

fn flags(s: &str) -> Vec<bool> {
    s.chars().map(|c| c == '1').collect()
}

#[test]
fn string_functions_match_swift() {
    let g = golden();
    assert!(g.strings.len() > 2000);
    let mut failures = Vec::new();
    for row in &g.strings {
        let input = &row[0];
        let b = flags(&row[1]);
        let actual_b = [
            input.only_roman_alphabet_or_number(),
            input.only_roman_alphabet(),
            input.is_english_dictionary_prefix(),
            input.is_english_dictionary_word(),
            input.contains_roman_alphabet(),
            input.is_english_sentence(),
            input.is_kana(),
        ];
        let actual_s = [
            input.to_katakana(),
            input.to_hiragana(),
            input.template_data_specific_escaped(),
            input.template_data_specific_unescaped(),
        ];
        if b != actual_b || row[2..] != actual_s {
            failures.push(format!(
                "{input:?}: flags {b:?} vs {actual_b:?}, strings {:?} vs {actual_s:?}",
                &row[2..]
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} mismatches, first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(10)]
    );
}

#[test]
fn character_functions_match_swift() {
    let g = golden();
    assert!(g.chars.len() > 2000);
    let mut failures = Vec::new();
    for row in &g.chars {
        let c = Character::new(&row[0]).unwrap();
        let b = flags(&row[1]);
        let actual_b = [
            CharacterUtils::is_kogana(&c),
            CharacterUtils::is_dakuten(&c),
            CharacterUtils::is_handakuten(&c),
            c.is_lowercase(),
            c.is_uppercase(),
        ];
        let actual_s = [
            CharacterUtils::kogaki(&c).into_string(),
            CharacterUtils::ogaki(&c).into_string(),
            CharacterUtils::dakuten(&c).into_string(),
            CharacterUtils::mudakuten(&c).into_string(),
            CharacterUtils::handakuten(&c).into_string(),
            CharacterUtils::muhandakuten(&c).into_string(),
            CharacterUtils::request_change(&c),
            c.to_katakana().into_string(),
            c.to_hiragana().into_string(),
            c.uppercased(),
            c.lowercased(),
        ];
        if b != actual_b || row[2..] != actual_s {
            failures.push(format!(
                "{:?}: flags {b:?} vs {actual_b:?}, strings {:?} vs {actual_s:?}",
                row[0],
                &row[2..]
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} mismatches, first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(10)]
    );
}

#[test]
fn float_description_matches_swift() {
    let g = golden();
    let mut failures = Vec::new();
    for row in &g.f32 {
        let value = f32::from_bits(row[0].parse().unwrap());
        let actual = float_description(value);
        if actual != row[1] {
            failures.push(format!(
                "f32 bits {}: swift {} rust {actual}",
                row[0], row[1]
            ));
        }
    }
    for row in &g.f64 {
        let value = f64::from_bits(row[0].parse().unwrap());
        let actual = double_description(value);
        if actual != row[1] {
            failures.push(format!(
                "f64 bits {}: swift {} rust {actual}",
                row[0], row[1]
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} mismatches, first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(10)]
    );
}

/// `replacing_occurrences` を Swift の `replacingOccurrences(of:with:)` の実測と照合する。
/// 各行は `[テキスト, 検索語, 置換語, 結果]`。正規等価な一致（`か\u{3099}` と `が` など）と、
/// 直後が Extend のとき置換しない規則の組合せを網羅する。
#[test]
fn replacing_occurrences_matches_swift() {
    let rows: Vec<Vec<String>> = serde_json::from_str(include_str!("golden/replace.json")).unwrap();
    assert!(rows.len() > 10000, "{}", rows.len());
    let (known, failures): (Vec<_>, Vec<_>) = rows
        .iter()
        .filter_map(|r| {
            let actual = swift_utils::string_utils::replacing_occurrences(&r[0], &r[1], &r[2]);
            (actual != r[3]).then(|| {
                (
                    r[0].contains('\u{344}') || r[1].contains('\u{344}'),
                    format!("{:?} / {:?} -> {:?}, swift {:?}", r[0], r[1], actual, r[3]),
                )
            })
        })
        .partition(|(is_u344, _)| *is_u344);
    assert!(
        failures.is_empty(),
        "{} mismatches, first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(20)]
    );
    // 残る差（MAP.md「replacing_occurrences の残る差」）: U+0344 を含む入力だけ、Foundation の一致が正規等価と一致しない
    // （Foundation は U+0344 を U+0308 U+0301 と等価に扱わない）。この 3 件以外に差は無い。
    assert_eq!(known.len(), 3, "{known:#?}");
}
