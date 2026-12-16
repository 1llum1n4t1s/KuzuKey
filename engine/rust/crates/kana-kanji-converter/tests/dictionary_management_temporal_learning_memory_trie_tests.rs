//! `Tests/KanaKanjiConverterModuleTests/DictionaryManagement/TemporalLearningMemoryTrieTests.swift` の移植（5 件）。期待値は元のまま。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。同梱データの操作で、失敗したらテストが失敗してよい"
)]

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use kana_kanji_converter::dictionary_management::data_structure::DictionaryBuilder;
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::dictionary_management::learning_memory::{
    LearningManager, TemporalLearningMemoryTrie,
};

/// 元は `LearningManager.today`（実際の時刻）から読む。ここでは固定の日を渡す。
const DAY: u16 = 1000;

fn load_char_map() -> std::collections::HashMap<swift_utils::Character, u8> {
    let chid_url = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Tests/KanaKanjiConverterModuleTests/DictionaryMock/louds/charID.chid");
    let string = fs::read_to_string(chid_url).expect("charID.chid");
    DictionaryBuilder::char_id_map(&string)
}

fn chars(string: &str) -> Vec<u8> {
    LearningManager::key_to_chars(string, &load_char_map()).expect("keyToChars")
}

fn element(word: &str, ruby: &str, cid: CIDData, value: f32, adjust: f32) -> DicdataElement {
    DicdataElement::with_cid(
        word,
        ruby,
        cid.cid(),
        MIDData::一般.mid(),
        value,
        adjust,
        DicdataElementMetadata::EMPTY,
    )
}

#[test]
fn test_memorize_rejects_unrepresentable_text() {
    let mut trie = TemporalLearningMemoryTrie::new();
    for (ruby, word) in [
        ("テスト", "テ\tスト"),
        ("テ\tスト", "テスト"),
        ("", "テスト"),
    ] {
        let element = element(word, ruby, CIDData::一般名詞, -10.0, 0.0);
        // Supply IDs even for tab so rejection does not depend on the character map.
        trie.memorize(&element, &[1, 2, 3], DAY);
        assert!(trie.is_empty());
        assert!(trie.perfect_match(&[1, 2, 3]).is_empty());
    }
}

#[test]
fn test_memorize_and_match() {
    let mut trie = TemporalLearningMemoryTrie::new();
    let element1 = element("テスト", "テスト", CIDData::一般名詞, -10.0, 0.0);
    let element2 = element("テスター", "テスター", CIDData::一般名詞, -12.0, 0.0);

    trie.memorize(&element1, &chars(&element1.ruby), DAY);
    trie.memorize(&element2, &chars(&element2.ruby), DAY);

    let result1 = trie.perfect_match(&chars(&element1.ruby));
    assert_eq!(result1.len(), 1);
    assert_eq!(
        result1.first().map(|d| d.word.as_str()),
        Some(element1.word.as_str())
    );
    assert!(
        result1
            .first()
            .is_some_and(|d| d.metadata.contains(DicdataElementMetadata::IS_LEARNED))
    );

    let count = swift_utils::characters(&element2.ruby).len();
    let (dicdata, _) = trie.moving_toward_prefix_search(&chars(&element2.ruby), (count - 1)..count);
    let result2: Vec<DicdataElement> = dicdata.into_values().flatten().collect();
    assert_eq!(
        result2.iter().map(|d| d.word.clone()).collect::<Vec<_>>(),
        vec![element2.word.clone()]
    );

    let prefix_result = trie.prefix_match(&chars("テス"));
    let words: HashSet<String> = prefix_result.iter().map(|d| d.word.clone()).collect();
    let expected: HashSet<String> = [element1.word.clone(), element2.word.clone()]
        .into_iter()
        .collect();
    assert_eq!(words, expected);
}

#[test]
fn test_memorize_twice() {
    let mut trie = TemporalLearningMemoryTrie::new();
    let element1 = element("テスト", "テスト", CIDData::一般名詞, -10.0, 0.0);
    trie.memorize(&element1, &chars(&element1.ruby), DAY);

    let element2 = element("テスト", "テスト", CIDData::一般名詞, -10.0, 1.5);
    trie.memorize(&element2, &chars(&element2.ruby), DAY);

    let result1 = trie.perfect_match(&chars(&element1.ruby));
    assert_eq!(result1.len(), 1);
    assert_eq!(
        result1.first().map(|d| d.word.as_str()),
        Some(element1.word.as_str())
    );
    assert!(
        result1
            .first()
            .is_some_and(|d| d.metadata.contains(DicdataElementMetadata::IS_LEARNED))
    );
}

#[test]
fn test_memorize_update_count_and_forget() {
    let mut trie = TemporalLearningMemoryTrie::new();
    let element = element("テスター", "テスター", CIDData::一般名詞, -10.0, 0.0);
    let char_ids = chars(&element.ruby);

    trie.memorize(&element, &char_ids, DAY);
    let mut stored = trie.perfect_match(&char_ids).remove(0);
    let adjust1 = stored.adjust;

    trie.memorize(&element, &char_ids, DAY);
    stored = trie.perfect_match(&char_ids).remove(0);
    let adjust2 = stored.adjust;

    assert!(adjust2 > adjust1);
    assert_eq!(trie.perfect_match(&char_ids).len(), 1);

    assert!(trie.forget(&stored, &char_ids));
    assert!(trie.perfect_match(&char_ids).is_empty());
}

#[test]
fn test_coarse_forget() {
    let mut trie = TemporalLearningMemoryTrie::new();
    let element1 = element("テスター", "テスター", CIDData::一般名詞, -10.0, 0.0);
    let element2 = element("テスター", "テスター", CIDData::固有名詞, -10.0, 0.0);
    let char_ids = chars("テスター");

    trie.memorize(&element1, &char_ids, DAY);
    trie.memorize(&element2, &char_ids, DAY);

    // 単語としては2種類存在
    assert_eq!(trie.perfect_match(&char_ids).len(), 2);

    // forgetする場合、両方が同時に削除される（表層形の一致で判断＝粗い一致）
    assert!(trie.forget(&element1, &char_ids));
    assert!(trie.perfect_match(&char_ids).is_empty());
}

/// 足した品詞（ADR-035）は、前の版でも読める元の品詞で覚える。もう一度覚えても同じ語として数える。
#[test]
fn test_memorize_stores_the_original_part_of_speech() {
    let mut trie = TemporalLearningMemoryTrie::new();
    let mut element = element("読ま", "ヨマ", CIDData::一般名詞, -5.0, 0.0);
    element.lcid = CIDData::FIRST_EXTENDED;
    element.rcid = CIDData::FIRST_EXTENDED + 1;
    let chars = chars("ヨマ");
    trie.memorize(&element, &chars, DAY);
    trie.memorize(&element, &chars, DAY);
    let stored = trie.perfect_match(&chars);
    assert_eq!(stored.len(), 1);
    assert!(
        stored
            .iter()
            .all(|e| e.lcid < CIDData::TOTAL_COUNT && e.rcid < CIDData::TOTAL_COUNT)
    );
    assert!(trie.forget(&element, &chars));
    assert!(trie.perfect_match(&chars).is_empty());
}
