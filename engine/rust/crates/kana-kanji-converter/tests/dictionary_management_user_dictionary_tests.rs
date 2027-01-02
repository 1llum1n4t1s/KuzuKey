#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。失敗したらテストが失敗してよい"
)]

use std::fs;
use std::path::{Path, PathBuf};

use kana_kanji_converter::converter_api::convert_request_options::{
    TypoCorrectionMode, ZenzaiMode,
};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::{
    ConversionResult, ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode,
};
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::{ComposingText, InputStyle};

fn default_dictionary_url() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
    )
}

struct TempDirectory(PathBuf);

impl TempDirectory {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp directory");
        Self(path)
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn entry(word: &str, ruby: &str) -> DicdataElement {
    DicdataElement::with_cid(
        word,
        ruby,
        CIDData::固有名詞.cid(),
        MIDData::一般.mid(),
        -5.0,
        0.0,
        DicdataElementMetadata::EMPTY,
    )
}

fn words_of(entries: &[DicdataElement]) -> Vec<&str> {
    entries.iter().map(|e| e.word.as_str()).collect()
}

fn options(user_dictionary_url: &Path) -> ConvertRequestOptions {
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
        user_dictionary_url.to_path_buf(),
        TextReplacer::empty(),
        None,
        ZenzaiMode::off(),
        true,
        false,
        TypoCorrectionMode::Disabled,
        None,
    )
}

fn request(
    converter: &mut KanaKanjiConverter,
    reading: &str,
    user_dictionary_url: &Path,
) -> ConversionResult {
    let mut text = ComposingText::default();
    text.insert_str_at_cursor_position(reading, &InputStyle::Direct);
    converter.request_candidates(&text, &options(user_dictionary_url))
}

#[test]
fn split_separates_entries_that_cannot_be_written() {
    let store = DicdataStore::new(&default_dictionary_url(), false);
    let entries = vec![
        entry("a", "ア"),
        entry("b", "ヷ"),
        entry("c", "ＡＢ"),
        entry("d", ""),
        entry("e\tx", "イ"),
        entry("f", "イ\tウ"),
        entry("g", "ー・ヴ"),
    ];
    let (writable, others) = store.split_user_dictionary_entries(entries);
    assert_eq!(words_of(&writable), ["a", "g"]);
    assert_eq!(words_of(&others), ["b", "c", "d", "e\tx", "f"]);
}

#[test]
fn split_drops_rows_over_the_loudstxt3_limit_for_one_reading() {
    let store = DicdataStore::new(&default_dictionary_url(), false);
    let mut entries: Vec<DicdataElement> = (0..65_536)
        .map(|index| entry(&format!("w{index}"), "ア"))
        .collect();
    entries.push(entry("other", "イ"));
    let (writable, others) = store.split_user_dictionary_entries(entries);
    assert_eq!(writable.len(), 65_536);
    assert_eq!(words_of(&others), ["w65535"]);
    assert_eq!(writable.last().map(|e| e.word.as_str()), Some("other"));
}

#[test]
fn split_writes_nothing_without_a_char_id_file() {
    let missing = TempDirectory::new("kuzukey-udic-no-chid");
    let store = DicdataStore::new(&missing.0, false);
    let (writable, others) = store.split_user_dictionary_entries(vec![entry("a", "ア")]);
    assert!(writable.is_empty());
    assert_eq!(words_of(&others), ["a"]);
}

#[test]
fn exported_user_dictionary_is_found_by_the_converter() {
    let directory = TempDirectory::new("kuzukey-udic-roundtrip");
    let mut converter = KanaKanjiConverter::with_dictionary_url(&default_dictionary_url(), false);
    let words = vec![entry("ZORUGE", "ゾルゲフ"), entry("ZORUGE2", "ゾルゲフ")];
    let shortcuts = vec![entry("ZORUSHORT", "ゾル")];
    converter
        .export_user_dictionary(&words, &shortcuts, &directory.0)
        .expect("export");
    assert!(directory.0.join("user.louds").exists());
    assert!(directory.0.join("user_shortcuts.louds").exists());
    converter.update_user_dictionary_url(&directory.0, true);

    let result = request(&mut converter, "ぞるげふ", &directory.0);
    let candidate = result
        .main_results
        .iter()
        .find(|candidate| candidate.text == "ZORUGE")
        .expect("the user word is a candidate");
    assert!(candidate.data.iter().any(|data| {
        data.metadata
            .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY)
    }));
    assert!(
        result
            .main_results
            .iter()
            .any(|candidate| candidate.text == "ZORUGE2")
    );

    let result = request(&mut converter, "ぞる", &directory.0);
    assert!(
        result
            .main_results
            .iter()
            .any(|candidate| candidate.text == "ZORUSHORT")
    );

    let result = request(&mut converter, "ぞるげ", &directory.0);
    assert!(
        result
            .prediction_results
            .iter()
            .any(|candidate| candidate.text == "ZORUGE")
    );
}

#[test]
fn user_shard_is_read_once_and_dropped_on_reload() {
    let directory = TempDirectory::new("kuzukey-udic-shard");
    let store = DicdataStore::new(&default_dictionary_url(), false);
    store
        .export_user_dictionary(&[entry("ZORUGE", "ゾルゲフ")], &[], &directory.0)
        .expect("export");
    let shard = directory.0.join("user0.loudstxt3");
    assert!(shard.exists());

    let mut state = store.prepare_state();
    assert!(state.user_dictionary_shard("user0").is_none());
    state.update_user_dictionary_url(&directory.0, false);
    let first = state.user_dictionary_shard("user0").expect("read shard");
    assert!(!first.is_empty());

    fs::remove_file(&shard).expect("remove shard");
    let second = state
        .user_dictionary_shard("user0")
        .expect("cached shard survives");
    assert_eq!(*first, *second);

    state.update_user_dictionary_url(&directory.0, true);
    assert!(state.user_dictionary_shard("user0").is_none());
}

#[test]
fn reloading_the_user_dictionary_applies_to_the_current_input() {
    let missing = Path::new("./no-user-dictionary");
    let mut converter = KanaKanjiConverter::with_dictionary_url(&default_dictionary_url(), false);
    let has_word = |converter: &mut KanaKanjiConverter, reading: &str| {
        request(converter, reading, missing)
            .main_results
            .iter()
            .any(|candidate| candidate.text.starts_with("登録〓"))
    };
    for (words, reading, expected) in [
        (Vec::new(), "ずもも", false),
        (vec![entry("登録〓", "ズモモ")], "ずももは", true),
        (Vec::new(), "ずももはあ", false),
    ] {
        converter.import_dynamic_user_dictionary(words, Vec::new());
        converter.update_user_dictionary_url(missing, true);
        assert_eq!(has_word(&mut converter, reading), expected);
    }
}

#[test]
fn a_removed_user_word_does_not_remain_in_the_predictions() {
    let missing = Path::new("./no-user-dictionary");
    let mut converter = KanaKanjiConverter::with_dictionary_url(&default_dictionary_url(), false);
    let mut listed = |words: Vec<DicdataElement>, reading: &str| {
        converter.import_dynamic_user_dictionary(words, Vec::new());
        converter.update_user_dictionary_url(missing, true);
        request(&mut converter, reading, missing)
            .main_results
            .iter()
            .any(|candidate| candidate.text == "登録〓ありがたい")
    };
    assert!(listed(vec![entry("登録〓", "ズモモ")], "ずももありが"));
    assert!(!listed(Vec::new(), "ずももありがた"));
}
