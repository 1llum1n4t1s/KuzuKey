//! Rust が使う Unicode ライブラリ（unicode-segmentation・unicode-normalization）を、
//! Swift 6.4.3 の実測（`tests/golden/unicode.json`・`segmentation.json`）と全スカラーで比べる。
#![expect(
    clippy::unwrap_used,
    reason = "テストの補助関数。固定の入力・同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use serde::Deserialize;
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Deserialize)]
struct Tables {
    nfd: Vec<Vec<String>>,
    nfc: Vec<Vec<String>>,
    #[serde(rename = "xExtend")]
    x_extend: String,
    #[serde(rename = "scX")]
    sc_x: String,
    #[serde(rename = "singleNotOne")]
    single_not_one: String,
}

#[derive(Deserialize)]
struct Segmentation {
    seg: Vec<Vec<String>>,
    nfc: Vec<Vec<String>>,
}

fn tables() -> Tables {
    serde_json::from_str(include_str!("golden/unicode.json")).unwrap()
}

fn parse_ranges(spec: &str) -> Vec<u32> {
    if spec.is_empty() {
        return Vec::new();
    }
    spec.split(',')
        .flat_map(|part| {
            let (a, b) = part.split_once('-').unwrap_or((part, part));
            u32::from_str_radix(a, 16).unwrap()..=u32::from_str_radix(b, 16).unwrap()
        })
        .collect()
}

fn scalars(hex: &str) -> String {
    hex.split(' ')
        .map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap())
        .collect()
}

fn all_chars() -> impl Iterator<Item = char> {
    (0..=0x10_FFFFu32).filter_map(char::from_u32)
}

/// 比べた結果の差を、版の差として MAP.md に書く。
fn report(name: &str, diffs: &[String]) {
    assert!(
        diffs.is_empty(),
        "{name}: {} differences, first: {:#?}",
        diffs.len(),
        diffs.iter().take(400).collect::<Vec<_>>()
    );
}

#[test]
fn nfd_of_every_scalar_matches_swift() {
    let t = tables();
    let swift: std::collections::HashMap<u32, String> = t
        .nfd
        .iter()
        .map(|r| (u32::from_str_radix(&r[0], 16).unwrap(), scalars(&r[1])))
        .collect();
    let diffs: Vec<String> = all_chars()
        .filter_map(|c| {
            let rust: String = c.to_string().nfd().collect();
            let expected = swift
                .get(&u32::from(c))
                .cloned()
                .unwrap_or_else(|| c.to_string());
            (rust != expected)
                .then(|| format!("U+{:X}: rust {rust:?} swift {expected:?}", u32::from(c)))
        })
        .collect();
    report("nfd", &diffs);
}

#[test]
fn nfc_of_every_scalar_matches_swift() {
    let t = tables();
    let swift: std::collections::HashMap<u32, String> = t
        .nfc
        .iter()
        .map(|r| (u32::from_str_radix(&r[0], 16).unwrap(), scalars(&r[1])))
        .collect();
    let diffs: Vec<String> = all_chars()
        .filter_map(|c| {
            let rust: String = c.to_string().nfc().collect();
            let expected = swift
                .get(&u32::from(c))
                .cloned()
                .unwrap_or_else(|| c.to_string());
            (rust != expected)
                .then(|| format!("U+{:X}: rust {rust:?} swift {expected:?}", u32::from(c)))
        })
        .collect();
    report("nfc", &diffs);
}

#[test]
fn single_scalar_grapheme_behaviour_matches_swift() {
    let t = tables();
    let x_extend: std::collections::HashSet<u32> = parse_ranges(&t.x_extend).into_iter().collect();
    let sc_x: std::collections::HashSet<u32> = parse_ranges(&t.sc_x).into_iter().collect();
    let not_one: std::collections::HashSet<u32> =
        parse_ranges(&t.single_not_one).into_iter().collect();
    let mut diffs = Vec::new();
    for c in all_chars() {
        let v = u32::from(c);
        let a = format!("x{c}").graphemes(true).count() == 1;
        let b = format!("{c}x").graphemes(true).count() == 1;
        let one = c.to_string().graphemes(true).count() != 1;
        if a != x_extend.contains(&v) {
            diffs.push(format!("U+{v:X}: x+c one cluster rust {a}"));
        }
        if b != sc_x.contains(&v) {
            diffs.push(format!("U+{v:X}: c+x one cluster rust {b}"));
        }
        if one != not_one.contains(&v) {
            diffs.push(format!("U+{v:X}: c alone rust not-one {one}"));
        }
    }
    // 既知の差（MAP.md「Unicode の版の差」）: unicode-segmentation（Unicode 17 系）が Extend とみる 37 スカラーを、
    // Swift 6.4.3 は Extend とみない。それ以外の差は無いことを固定する。
    assert!(
        diffs
            .iter()
            .all(|d| d.contains("x+c one cluster rust true")),
        "unexpected kind of difference: {:#?}",
        diffs
            .iter()
            .filter(|d| !d.contains("x+c one cluster rust true"))
            .take(20)
            .collect::<Vec<_>>()
    );
    assert_eq!(diffs.len(), 37, "{diffs:#?}");
}

#[test]
fn grapheme_clusters_of_representative_sequences_match_swift() {
    let g: Segmentation = serde_json::from_str(include_str!("golden/segmentation.json")).unwrap();
    let diffs: Vec<String> = g
        .seg
        .iter()
        .filter_map(|r| {
            let lens: Vec<String> = r[0]
                .graphemes(true)
                .map(|c| c.chars().count().to_string())
                .collect();
            let rust = lens.join(",");
            (rust != r[1]).then(|| format!("{:?}: rust {rust} swift {}", r[0], r[1]))
        })
        .collect();
    // 既知の差（MAP.md「Unicode の版の差」）: 直前に子音の無い Virama（U+094D・U+09CD・U+1B44）の直後に子音が続く列で、
    // Rust は 1 つの書記素にまとめ、Swift は分ける。それ以外の列は全部一致する。
    let virama_only = g.seg.iter().all(|r| {
        let rust: String = r[0]
            .graphemes(true)
            .map(|c| c.chars().count().to_string())
            .collect::<Vec<_>>()
            .join(",");
        rust == r[1]
            || r[0]
                .chars()
                .any(|c| matches!(c, '\u{94D}' | '\u{9CD}' | '\u{1B44}'))
    });
    assert!(
        virama_only,
        "a difference other than the documented Virama one exists"
    );
    assert_eq!(diffs.len(), 321, "{diffs:#?}");
}

#[test]
fn nfc_and_nfd_of_representative_sequences_match_swift() {
    let g: Segmentation = serde_json::from_str(include_str!("golden/segmentation.json")).unwrap();
    let diffs: Vec<String> = g
        .nfc
        .iter()
        .filter_map(|r| {
            let nfc: String = r[0].nfc().collect();
            let nfd: String = r[0].nfd().collect();
            (nfc != scalars(&r[1]) || nfd != scalars(&r[2])).then(|| {
                format!(
                    "{:?}: rust nfc {nfc:?} nfd {nfd:?}; swift {:?} {:?}",
                    r[0],
                    scalars(&r[1]),
                    scalars(&r[2])
                )
            })
        })
        .collect();
    report("nfc/nfd sequences", &diffs);
}

fn set_of(spec: &str) -> std::collections::HashSet<u32> {
    parse_ranges(spec).into_iter().collect()
}

#[derive(Deserialize)]
struct CaseTables {
    lowercase: String,
    uppercase: String,
    #[serde(rename = "lowercaseMap")]
    lowercase_map: Vec<Vec<String>>,
    #[serde(rename = "uppercaseMap")]
    uppercase_map: Vec<Vec<String>>,
    #[serde(rename = "icuLetter")]
    icu_letter: String,
    #[serde(rename = "icuNumber")]
    icu_number: String,
    #[serde(rename = "icuSeparator")]
    icu_separator: String,
    #[serde(rename = "icuSpace")]
    icu_space: String,
    #[serde(rename = "replaceStop")]
    replace_stop: String,
}

#[test]
fn case_and_class_tables_agree_with_swift_for_every_scalar() {
    use swift_utils::{Character, swift_unicode};
    let t: CaseTables = serde_json::from_str(include_str!("golden/unicode.json")).unwrap();
    let (lower, upper) = (set_of(&t.lowercase), set_of(&t.uppercase));
    let (letter, number) = (set_of(&t.icu_letter), set_of(&t.icu_number));
    let (sep, space, stop) = (
        set_of(&t.icu_separator),
        set_of(&t.icu_space),
        set_of(&t.replace_stop),
    );
    let lower_map: std::collections::HashMap<u32, String> = t
        .lowercase_map
        .iter()
        .map(|r| (u32::from_str_radix(&r[0], 16).unwrap(), scalars(&r[1])))
        .collect();
    let upper_map: std::collections::HashMap<u32, String> = t
        .uppercase_map
        .iter()
        .map(|r| (u32::from_str_radix(&r[0], 16).unwrap(), scalars(&r[1])))
        .collect();
    let mut diffs = Vec::new();
    for c in all_chars() {
        let v = u32::from(c);
        let ch = Character::from_char(c);
        let checks = [
            ("isLowercase", ch.is_lowercase() == lower.contains(&v)),
            ("isUppercase", ch.is_uppercase() == upper.contains(&v)),
            (
                "lowercased",
                ch.lowercased() == lower_map.get(&v).cloned().unwrap_or_else(|| c.to_string()),
            ),
            (
                "uppercased",
                ch.uppercased() == upper_map.get(&v).cloned().unwrap_or_else(|| c.to_string()),
            ),
            (
                "\\p{L}",
                swift_unicode::icu_is_letter(c) == letter.contains(&v),
            ),
            (
                "\\p{N}",
                swift_unicode::icu_is_number(c) == number.contains(&v),
            ),
            (
                "\\p{Z}",
                swift_unicode::icu_is_separator(c) == sep.contains(&v),
            ),
            ("\\s", swift_unicode::icu_is_space(c) == space.contains(&v)),
            (
                "replaceStop",
                swift_unicode::is_replace_stop(c) == stop.contains(&v),
            ),
        ];
        for (name, ok) in checks {
            if !ok {
                diffs.push(format!("U+{v:X} {name}"));
            }
        }
    }
    report("case/class tables", &diffs);
}
