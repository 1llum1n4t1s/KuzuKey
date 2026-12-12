//! `Tests/KanaKanjiConverterModuleTests/ConversionAlgorithms/ZenzPromptBuilderTests.swift` のうち、`KanaKanjiConverter` が持つ
//! Zenzai のメモ化キャッシュの所有に関する 2 件（元の `===` は `Arc::ptr_eq`）。

use std::sync::Arc;

use kana_kanji_converter::converter_api::KanaKanjiConverter;

#[test]
fn test_zenzai_memoization_cache_survives_stop_composition() {
    let mut converter = KanaKanjiConverter::without_dictionary();
    let cache = Arc::clone(converter.zenzai_memoization_cache());

    converter.stop_composition();

    assert!(Arc::ptr_eq(&cache, converter.zenzai_memoization_cache()));
}

#[test]
fn test_zenzai_memoization_cache_is_scoped_to_converter_and_can_be_purged() {
    let mut first_converter = KanaKanjiConverter::without_dictionary();
    let second_converter = KanaKanjiConverter::without_dictionary();
    let original_cache = Arc::clone(first_converter.zenzai_memoization_cache());

    assert!(!Arc::ptr_eq(
        &original_cache,
        second_converter.zenzai_memoization_cache()
    ));

    first_converter.purge_zenzai_memoization_cache();

    assert!(!Arc::ptr_eq(
        &original_cache,
        first_converter.zenzai_memoization_cache()
    ));
}
