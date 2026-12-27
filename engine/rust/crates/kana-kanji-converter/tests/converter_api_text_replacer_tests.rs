//! `Tests/KanaKanjiConverterModuleWithDefaultDictionaryTests/DicdataStoreTests/TextReplacerTests.swift` の移植（1 件）。期待値は、絵文字辞書 `eb15a8d` で余分な異体字セレクター（U+FE0F）が消えた分だけ元と違う。
//!
//! 元の `TextReplacer.withDefaultEmojiDictionary()`（Windows では `emoji_all_E16.0.txt`）と同じファイルを直接指す。

use std::path::{Path, PathBuf};

use kana_kanji_converter::converter_api::ReplacementTarget;
use kana_kanji_converter::converter_api::replacer::TextReplacer;

fn emoji_file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E16.0.txt",
    )
}

#[test]
fn test_emoji_text_replacer() {
    let text_replacer = TextReplacer::new(emoji_file);
    assert!(!text_replacer.is_empty());
    {
        let search_result =
            text_replacer.get_search_result("カニ", &[ReplacementTarget::Emoji], false);
        assert_eq!(search_result.len(), 1);
        assert_eq!(search_result[0].query, "かに");
        assert_eq!(search_result[0].text, "🦀");
    }
    {
        let search_result =
            text_replacer.get_search_result("テツヤ", &[ReplacementTarget::Emoji], false);
        assert_eq!(search_result.len(), 1);
        assert_eq!(search_result[0].query, "てつや");
        assert_eq!(search_result[0].text, "🫩");
    }
}
