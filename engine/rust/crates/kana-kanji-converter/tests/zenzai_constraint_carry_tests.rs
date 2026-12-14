//! 前の打鍵で選んだ候補を、次の変換の制約へ引き継ぐ範囲（ADR-032。本家と違う挙動）

use kana_kanji_converter::conversion_algorithms::zenzai::{PrefixConstraint, ZenzaiCache};
use kana_kanji_converter::converter_api::Candidate;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use kana_kanji_converter::input_management::{ComposingCount, ComposingText};

fn carried(words: &[(&str, &str)], convert_target: &str) -> String {
    let data = words
        .iter()
        .map(|&(word, ruby)| {
            DicdataElement::with_cid(word, ruby, 0, 0, 0.0, 0.0, DicdataElementMetadata::EMPTY)
        })
        .collect();
    let candidate = Candidate::simple("", 0.0, ComposingCount::InputCount(0), 0, data);
    let cache = ZenzaiCache::new(
        ComposingText::new(0, Vec::new(), String::new()),
        PrefixConstraint::from_bytes(Vec::new()),
        Some(candidate),
        None,
        None,
    );
    let next = ComposingText::new(0, Vec::new(), convert_target.to_string());
    String::from_utf8_lossy(&cache.get_new_constraint(&next).constraint).into_owned()
}

#[test]
fn test_last_word_is_not_carried() {
    let words = [
        ("今日", "キョウ"),
        ("は", "ハ"),
        ("いい", "イイ"),
        ("て", "テ"),
    ];
    assert_eq!(carried(&words, "きょうはいいてん"), "今日はいい");
    assert_eq!(carried(&words[..1], "きょうは"), "");
}
