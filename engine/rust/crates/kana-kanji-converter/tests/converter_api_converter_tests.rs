//! `Tests/KanaKanjiConverterModuleTests/ConverterAPI/ConverterTests.swift` の移植（2 件）。期待値は元のまま。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use kana_kanji_converter::converter_api::convert_request_options::TypoCorrectionMode;
use kana_kanji_converter::converter_api::convert_request_options::ZenzaiMode;
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::{
    ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode,
};
use kana_kanji_converter::dictionary_management::data_structure::DictionaryBuilder;
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::{ComposingText, InputStyle};
use swift_utils::{Character, characters};

fn dictionary_url() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Tests/KanaKanjiConverterModuleTests/DictionaryMock")
}

fn request_options_with(shared_container_url: PathBuf) -> ConvertRequestOptions {
    ConvertRequestOptions::new(
        5,
        PredictionMode::AutoMix,
        PredictionMode::Disabled,
        KeyboardLanguage::JaJP,
        true,
        false,
        false,
        LearningType::Nothing,
        0,
        false,
        PathBuf::new(),
        shared_container_url,
        TextReplacer::empty(),
        Some(Vec::new()),
        ZenzaiMode::off(),
        false,
        false,
        TypoCorrectionMode::Automatic,
        None,
    )
}

fn request_options() -> ConvertRequestOptions {
    request_options_with(PathBuf::new())
}

// 変換されてはいけないケースを示す
#[test]
fn test_must_not_cases() {
    // 改行文字に対して本当に改行が入ってしまうケース
    let mut converter = KanaKanjiConverter::with_dictionary_url(&dictionary_url(), false);
    let mut c = ComposingText::default();
    c.insert_str_at_cursor_position("\\n", &InputStyle::Direct);
    let results = converter.request_candidates(&c, &request_options());
    assert!(!results.main_results.is_empty());
    assert!(!results.main_results.iter().any(|x| x.text == "\n"));
}

struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn load_char_ids(dict_url: &Path) -> HashMap<Character, u8> {
    let path = dict_url.join("louds/charID.chid");
    let string = fs::read_to_string(path).expect("read charID");
    characters(&string)
        .into_iter()
        .enumerate()
        .map(|(offset, c)| (c, u8::try_from(offset).expect("charID offset")))
        .collect()
}

#[test]
fn test_user_shortcuts_exact_match_conversion() {
    // 1) Export user_shortcuts using exportDictionary with system charID mapping
    let user_dir = std::env::temp_dir().join(format!(
        "AzooKeyTests-user-shortcuts-{}-{}",
        std::process::id(),
        "conv"
    ));
    let _ = fs::remove_dir_all(&user_dir);
    fs::create_dir_all(&user_dir).expect("create dir");
    let _cleanup = Cleanup(user_dir.clone());

    let char_map = load_char_ids(&dictionary_url());
    let entries = vec![DicdataElement::new(
        "よろしくお願いします",
        "ヨロ",
        CIDData::固有名詞.cid(),
        CIDData::固有名詞.cid(),
        MIDData::一般.mid(),
        -5.0,
        0.0,
        DicdataElementMetadata::EMPTY,
    )];
    DictionaryBuilder::export_dictionary(
        &entries,
        &user_dir,
        "user_shortcuts",
        false,
        &char_map,
        None,
    )
    .expect("export");

    // 2) Wire converter with DictionaryMock and point sharedContainerURL to userDir
    let mut converter = KanaKanjiConverter::with_dictionary_url(&dictionary_url(), false);
    let mut c = ComposingText::default();
    c.insert_str_at_cursor_position("よろ", &InputStyle::Direct);

    let opts = request_options_with(user_dir);

    {
        let results = converter.request_candidates(&c, &opts);
        assert!(
            results
                .main_results
                .iter()
                .any(|x| x.text == "よろしくお願いします" && !x.is_learning_target)
        );
    }
    {
        // 「よろし」には反応させない
        c.insert_str_at_cursor_position("し", &InputStyle::Direct);

        let results = converter.request_candidates(&c, &opts);
        assert!(
            !results
                .main_results
                .iter()
                .any(|x| x.text == "よろしくお願いします" && !x.is_learning_target)
        );
    }
}
