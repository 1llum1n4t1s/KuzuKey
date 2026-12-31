//! 前の打鍵で選んだ候補を、次の変換の制約へ引き継ぐ範囲（ADR-032。本家と違う挙動）

use kana_kanji_converter::conversion_algorithms::zenzai::zenz::zenz_candidate_evaluator::KeptKatakanaWord;
use kana_kanji_converter::conversion_algorithms::zenzai::{
    PrefixConstraint, ZenzaiCache, word_split_by_model,
};
use kana_kanji_converter::converter_api::Candidate;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use kana_kanji_converter::input_management::{ComposingCount, ComposingText};

fn candidate(words: &[(&str, &str)], metadata: DicdataElementMetadata) -> Candidate {
    let data = words
        .iter()
        .map(|&(word, ruby)| DicdataElement::with_cid(word, ruby, 0, 0, 0.0, 0.0, metadata))
        .collect();
    Candidate::simple("", 0.0, ComposingCount::InputCount(0), 0, data)
}

fn carried(words: &[(&str, &str)], convert_target: &str) -> String {
    let candidate = candidate(words, DicdataElementMetadata::EMPTY);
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

fn cache_with(candidate: Option<Candidate>, constraint: &str) -> ZenzaiCache {
    ZenzaiCache::new(
        ComposingText::new(0, Vec::new(), String::new()),
        PrefixConstraint::from_bytes(constraint.as_bytes().to_vec()),
        candidate.clone(),
        candidate,
        None,
    )
}

fn displayed(cache: &ZenzaiCache, convert_target: &str) -> String {
    let next = ComposingText::new(0, Vec::new(), convert_target.to_string());
    String::from_utf8_lossy(&cache.get_display_constraint(&next).constraint).into_owned()
}

/// ローマ字の打ちかけの間は、最後の語も残して前の先頭の候補を見せる（ADR-051）
#[test]
fn test_display_constraint_keeps_the_last_word() {
    let words = [("今日", "キョウ"), ("は", "ハ"), ("いい", "イイ")];
    let cache = cache_with(
        Some(candidate(&words, DicdataElementMetadata::EMPTY)),
        "無視される",
    );
    assert_eq!(displayed(&cache, "きょうはいいk"), "今日はいい");
    assert_eq!(displayed(&cache, "きょうは"), "今日は");
    assert_eq!(displayed(&cache, "きょうk"), "今日");
    assert_eq!(displayed(&cache, "あ"), "");
    let cache = cache_with(None, "今日");
    assert_eq!(displayed(&cache, "きょうk"), "今日");
}

/// `draft` の語に戻した表記（切っていないなら `None`）
fn kept(
    draft: &[(&str, &str)],
    carried: &[(&str, &str)],
    metadata: DicdataElementMetadata,
) -> Option<String> {
    word_split_by_model(
        &candidate(draft, DicdataElementMetadata::EMPTY),
        &candidate(carried, metadata),
    )
}

#[test]
fn test_latin_word_must_not_split_katakana_word() {
    let draft = [
        ("新", "シン"),
        ("ランタイム", "ランタイム"),
        ("不要", "フヨウ"),
    ];
    let split = [
        ("新", "シン"),
        ("LAN", "ラン"),
        ("タイム", "タイム"),
        ("不要", "フヨウ"),
    ];
    let none = DicdataElementMetadata::EMPTY;
    assert_eq!(kept(&draft, &split, none), Some("新ランタイム".to_string()));
    let mut corrected = split;
    corrected[0].0 = "真";
    assert_eq!(
        kept(&draft, &corrected, none),
        Some("真ランタイム".to_string())
    );
    for metadata in [
        DicdataElementMetadata::IS_FROM_USER_DICTIONARY,
        DicdataElementMetadata::IS_LEARNED,
    ] {
        assert_eq!(kept(&draft, &split, metadata), None);
    }
    let windows = [("ウィンドウズ", "ウィンドウズ")];
    assert_eq!(kept(&windows, &[("Windows", "ウィンドウズ")], none), None);
    let cable = [("ラン", "ラン"), ("ケーブル", "ケーブル")];
    let lan_cable = [("LAN", "ラン"), ("ケーブル", "ケーブル")];
    assert_eq!(kept(&cable, &lan_cable, none), None);
}

#[test]
fn test_latin_word_must_not_split_kanji_word() {
    let draft = [("敬具", "ケイグ")];
    let none = DicdataElementMetadata::EMPTY;
    for latin in ["K.", "KEI"] {
        let split = [(latin, "ケイ"), ("具", "グ")];
        assert_eq!(kept(&draft, &split, none), Some("敬具".to_string()));
    }
    let katakana = [("ケイ", "ケイ"), ("具", "グ")];
    assert_eq!(kept(&draft, &katakana, none), Some("敬具".to_string()));
    assert_eq!(kept(&draft, &[("ケイグ", "ケイグ")], none), None);
    assert_eq!(kept(&draft, &[("系", "ケイ"), ("具", "グ")], none), None);
    let runtime = [("ランタイム", "ランタイム")];
    let pieces = [("ラン", "ラン"), ("タイム", "タイム")];
    assert_eq!(kept(&runtime, &pieces, none), None);
}

/// 最後の語は、比べる相手の語の終わりより先に終われないので、切り直しにならない。
/// `all_zenzai` は、最後の語だけが英字・読みのままのカタカナのときは、制約なしの変換を作らない（ADR-051）
#[test]
fn test_last_word_never_splits_a_word() {
    let none = DicdataElementMetadata::EMPTY;
    let draft = [("新", "シン"), ("ランタイム", "ランタイム")];
    for last in ["LAN", "ランタイム", "Runtime"] {
        let carried = [("新", "シン"), (last, "ランタイム")];
        assert_eq!(kept(&draft, &carried, none), None, "{last}");
    }
    let split = [("新", "シン"), ("LAN", "ラン"), ("タイム", "タイム")];
    assert!(kept(&draft, &split, none).is_some());
}

#[test]
fn test_katakana_word_refuses_only_latin_that_splits_it() {
    let word = KeptKatakanaWord {
        byte_offset: 0,
        latin_words: vec!["Windows".to_string()],
    };
    assert!(word.refuses(b"L"));
    assert!(!word.refuses(b"W"));
    assert!(!word.refuses(b"Win"));
    assert!(!word.refuses(b"w"));
    assert!(!word.refuses("蘭".as_bytes()));
}
