//! 打っている途中の読みから予測する語（ADR-046）。Swift 版にはない拡張なので、期待値は Rust 側の仕様。

use std::path::{Path, PathBuf};

use kana_kanji_converter::converter_api::convert_request_options::{
    TypoCorrectionMode, ZenzaiMode,
};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::{
    Candidate, ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::{ComposingText, InputStyle};

fn converter() -> KanaKanjiConverter {
    let url = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
    );
    KanaKanjiConverter::with_dictionary_url(&url, false)
}

fn options() -> ConvertRequestOptions {
    ConvertRequestOptions::new(
        10,
        PredictionMode::AutoMix,
        PredictionMode::Disabled,
        KeyboardLanguage::JaJP,
        false,
        false,
        false,
        LearningType::Nothing,
        0,
        false,
        PathBuf::from("./test"),
        PathBuf::from("./test"),
        TextReplacer::empty(),
        None,
        ZenzaiMode::off(),
        true,
        false,
        TypoCorrectionMode::Disabled,
        None,
    )
}

fn predict(
    converter: &mut KanaKanjiConverter,
    keys: &str,
    style: InputStyle,
    limit: usize,
) -> Vec<Candidate> {
    let mut composing_text = ComposingText::default();
    composing_text.insert_str_at_cursor_position(keys, &style);
    converter.request_word_predictions(&composing_text, &options(), limit)
}

fn readings(candidate: &Candidate) -> String {
    candidate
        .data
        .iter()
        .map(|element| element.ruby.as_str())
        .collect()
}

fn texts(candidates: &[Candidate]) -> Vec<&str> {
    candidates.iter().map(|c| c.text.as_str()).collect()
}

#[test]
fn predicts_longer_words_within_the_depth_limit() {
    let mut converter = converter();
    for (keys, prefix, longest) in [("げ", "ゲ", 4), ("げん", "ゲン", 7)] {
        let found = predict(&mut converter, keys, InputStyle::Direct, 32);
        assert_eq!(found.len(), 32);
        for candidate in &found {
            let ruby = readings(candidate);
            let length = ruby.chars().count();
            assert!(ruby.starts_with(prefix), "{ruby}");
            assert!(length > keys.chars().count() && length <= longest, "{ruby}");
        }
        // 点の高い順
        assert!(found.windows(2).all(|pair| pair[0].value >= pair[1].value));
    }
}

#[test]
fn finds_frequent_words_from_one_character_and_repeats_them() {
    let mut converter = converter();
    let first = predict(&mut converter, "げ", InputStyle::Direct, 8);
    assert!(texts(&first).contains(&"現在"), "{:?}", texts(&first));
    // 2 回目は覚えた分から、同じ語を返す
    let second = predict(&mut converter, "げ", InputStyle::Direct, 8);
    assert_eq!(texts(&first), texts(&second));
}

#[test]
fn widens_a_trailing_roman_letter() {
    let mut converter = converter();
    let found = predict(&mut converter, "genz", InputStyle::Roman2Kana, 16);
    assert!(texts(&found).contains(&"現在"), "{:?}", texts(&found));
    assert!(found.iter().all(|c| readings(c).starts_with("ゲンザ")
        || readings(c).starts_with("ゲンジ")
        || readings(c).starts_with("ゲンズ")
        || readings(c).starts_with("ゲンゼ")
        || readings(c).starts_with("ゲンゾ")));
    // かなが 1 字も無いうちは出さない
    assert!(predict(&mut converter, "g", InputStyle::Roman2Kana, 16).is_empty());
    assert!(predict(&mut converter, "", InputStyle::Direct, 16).is_empty());
}
