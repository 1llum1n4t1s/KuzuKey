//! `Tests/KanaKanjiConverterModuleTests/DictionaryManagement/JapaneseNumberConversionTests.swift` の移植（1 件）。期待値は元のまま。

use std::path::Path;

use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;

#[test]
fn test_japanese_number_conversion() {
    let dicdata_store = DicdataStore::new(Path::new(""), false);
    {
        let result = dicdata_store.get_japanese_number_dicdata("イチマン");
        assert_eq!(result.len(), 2);
        assert!(result.iter().any(|d| d.word == "一万"));
        assert!(result.iter().any(|d| d.word == "10000"));
    }
    {
        let result =
            dicdata_store.get_japanese_number_dicdata("ニオクロクセンヨンヒャクマンキュウ");
        assert_eq!(result.len(), 2);
        assert!(result.iter().any(|d| d.word == "二億六千四百万九"));
        assert!(result.iter().any(|d| d.word == "264000009"));
    }
    {
        // 「シ」の先読みで後続文字を消費しないことと、「シチ」の分岐を確認する。
        for (reading, kanji, number) in [
            ("シ", "四", "4"),
            ("シチ", "七", "7"),
            ("シマル", "四〇", "40"),
            ("シジュウ", "四十", "40"),
        ] {
            let result = dicdata_store.get_japanese_number_dicdata(reading);
            assert_eq!(
                result.iter().map(|d| d.word.as_str()).collect::<Vec<_>>(),
                vec![kanji, number],
                "{reading}"
            );
        }
        assert!(
            dicdata_store
                .get_japanese_number_dicdata("シマエル")
                .is_empty()
        );
    }
    {
        assert_eq!(
            dicdata_store.get_japanese_number_dicdata("マルマン").len(),
            0
        );
        assert_eq!(dicdata_store.get_japanese_number_dicdata("アマン").len(), 0);
        assert_eq!(
            dicdata_store.get_japanese_number_dicdata("イチリン").len(),
            0
        );
        assert_eq!(
            dicdata_store
                .get_japanese_number_dicdata("ニムリョウタイスウサンガイ")
                .len(),
            0
        );
    }
}
