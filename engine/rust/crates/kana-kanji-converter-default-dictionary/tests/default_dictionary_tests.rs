//! `KanaKanjiConverterModuleWithDefaultDictionary` の移植の確認（Swift に対応するテストは無い。
//! 元の Swift のテストは `withDefaultDictionary` の結果を使うだけで、その解決そのものは試さない）。
//!
//! 資源バンドルの探し方は、Swift 6.4.3 の Windows で `Bundle.module` を実測した結果（MAP.md）と合わせる。
//! 実測は `tools/swift-golden/converter` の `BundleGolden`（`resolve`）。
//!
//! 辞書を使う確認は、既存のテストと同じく実辞書を直接指して、`*_with_dictionary_directory` の形で行う。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。一時フォルダーの作成や同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kana_kanji_converter::conversion_algorithms::LatticeNode;
use kana_kanji_converter::converter_api::convert_request_options::{
    TypoCorrectionMode, ZenzaiMode,
};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::session::AncoSessionRequest;
use kana_kanji_converter::converter_api::{
    ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode, ReplacementTarget,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::{ComposingText, InputStyle};
use kana_kanji_converter_default_dictionary::resource_bundle::{
    DICTIONARY_DIRECTORY_NAME, EMOJI_DICTIONARY_DIRECTORY_NAME, EMOJI_DICTIONARY_FILE_NAME,
    RESOURCE_BUNDLE_NAME,
};
use kana_kanji_converter_default_dictionary::{
    AncoSessionOptions, DefaultDictionaryError, ResourceBundle,
    anco_session_with_default_dictionary, anco_session_with_dictionary_directory,
    converter_with_default_dictionary, converter_with_dictionary_directory,
    dicdata_store_with_default_dictionary, dicdata_store_with_dictionary_directory,
    text_replacer_with_default_emoji_dictionary, text_replacer_with_emoji_dictionary_file,
};

fn storage(sub: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary")
        .join(sub)
}

fn dictionary_directory() -> PathBuf {
    storage("azooKey_dictionary_storage/Dictionary")
}

fn emoji_file() -> PathBuf {
    storage("azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E16.0.txt")
}

/// テストごとに別の一時フォルダー（並列実行で競合しない）。終わったら `Drop` で消す。
struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "kuzukey-default-dictionary-{}-{}-{label}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// ---- 資源バンドルの探し方（Swift で実測。BundleGolden の A〜F） ----

/// 実測 B: 実行ファイルの隣に `.bundle` があれば採用し、辞書は `<バンドル>/Dictionary`、
/// 絵文字は `<バンドル>/EmojiDictionary/emoji_all_E16.0.txt`。
#[test]
fn locates_bundle_next_to_main_bundle_directory() {
    let temp = TempDir::new("b");
    let bundle = temp.path().join(RESOURCE_BUNDLE_NAME);
    fs::create_dir_all(bundle.join("Dictionary")).expect("create dictionary");

    let found = ResourceBundle::locate_next_to(temp.path()).expect("bundle found");
    assert_eq!(found.root(), bundle);
    assert_eq!(found.dictionary_directory(), bundle.join("Dictionary"));
    assert_eq!(
        found.emoji_dictionary_file(),
        bundle.join("EmojiDictionary").join("emoji_all_E16.0.txt")
    );
}

/// 実測 A（実行ファイルだけでバンドルが無い）: 見つからない。作業フォルダーにバンドルがあっても探さない
/// （探す場所は実行ファイルのあるフォルダーだけ）。
#[test]
fn missing_bundle_is_an_error_and_lists_searched_directories() {
    let temp = TempDir::new("a");
    let error = ResourceBundle::locate_next_to(temp.path()).expect_err("no bundle");
    match &error {
        DefaultDictionaryError::ResourceBundleNotFound { searched } => {
            assert_eq!(searched, &[temp.path().to_path_buf()]);
        }
        other @ DefaultDictionaryError::ExecutablePathUnavailable(_) => {
            panic!("unexpected error: {other}")
        }
    }
    let message = error.to_string();
    assert!(message.contains(RESOURCE_BUNDLE_NAME), "{message}");
}

/// 実測 C: 空の `.bundle` フォルダーでも採用される（中身は見ない）。辞書のフォルダーは存在しなくてよい。
#[test]
fn empty_bundle_directory_is_accepted_without_checking_contents() {
    let temp = TempDir::new("c");
    fs::create_dir_all(temp.path().join(RESOURCE_BUNDLE_NAME)).expect("create bundle");
    let found = ResourceBundle::locate_next_to(temp.path()).expect("bundle found");
    assert!(!found.dictionary_directory().exists());
    assert!(!found.emoji_dictionary_file().exists());
}

/// 実測 D: `.bundle` という名前のファイルは採用されない。
#[test]
fn bundle_name_that_is_a_file_is_rejected() {
    let temp = TempDir::new("d");
    fs::write(temp.path().join(RESOURCE_BUNDLE_NAME), b"").expect("create file");
    assert!(matches!(
        ResourceBundle::locate_next_to(temp.path()),
        Err(DefaultDictionaryError::ResourceBundleNotFound { .. })
    ));
}

/// 探す場所は先頭から順で、フォルダーである最初のバンドルを採用する（元の `candidates` の順）。
#[test]
fn candidates_are_searched_in_order() {
    let first = TempDir::new("first");
    let second = TempDir::new("second");
    let third = TempDir::new("third");
    fs::create_dir_all(second.path().join(RESOURCE_BUNDLE_NAME)).expect("create bundle");
    fs::create_dir_all(third.path().join(RESOURCE_BUNDLE_NAME)).expect("create bundle");
    let directories = [
        first.path().to_path_buf(),
        second.path().to_path_buf(),
        third.path().to_path_buf(),
    ];
    let found = ResourceBundle::locate_in(&directories).expect("bundle found");
    assert_eq!(found.root(), second.path().join(RESOURCE_BUNDLE_NAME));
}

/// 探す場所が無いとき（親の無いパスなど）も、止まらずエラーを返す。
#[test]
fn no_candidates_is_an_error() {
    assert!(matches!(
        ResourceBundle::locate_in(&[]),
        Err(DefaultDictionaryError::ResourceBundleNotFound { searched }) if searched.is_empty()
    ));
}

/// テストの実行ファイルの隣には資源バンドルが無い。Swift なら `fatalError` で止まる所が、Rust ではエラーになる。
#[test]
fn default_resolution_returns_errors_instead_of_aborting() {
    assert!(matches!(
        ResourceBundle::locate(),
        Err(DefaultDictionaryError::ResourceBundleNotFound { .. })
    ));
    assert!(dicdata_store_with_default_dictionary(false).is_err());
    assert!(converter_with_default_dictionary(false).is_err());
    assert!(text_replacer_with_default_emoji_dictionary().is_err());
    assert!(
        anco_session_with_default_dictionary(request_options(), &AncoSessionOptions::default())
            .is_err()
    );
}

#[test]
fn bundle_layout_names_match_swift() {
    assert_eq!(
        RESOURCE_BUNDLE_NAME,
        "AzooKeyKanaKanjiConverter_KanaKanjiConverterModuleWithDefaultDictionary.bundle"
    );
    assert_eq!(DICTIONARY_DIRECTORY_NAME, "Dictionary");
    assert_eq!(EMOJI_DICTIONARY_DIRECTORY_NAME, "EmojiDictionary");
    assert_eq!(EMOJI_DICTIONARY_FILE_NAME, "emoji_all_E16.0.txt");
}

/// 配布物の置き場所を呼び出し側が決める形（`ResourceBundle::at`）。存在は確かめない。
#[test]
fn explicit_bundle_root_does_not_check_existence() {
    let bundle = ResourceBundle::at("does-not-exist");
    assert_eq!(
        bundle.dictionary_directory(),
        Path::new("does-not-exist/Dictionary")
    );
}

// ---- 辞書のフォルダーを引数で受け取る形（実辞書を直接指す） ----

fn request_options() -> ConvertRequestOptions {
    ConvertRequestOptions::new(
        10,
        PredictionMode::Disabled,
        PredictionMode::Disabled,
        KeyboardLanguage::JaJP,
        true,
        false,
        false,
        LearningType::Nothing,
        0,
        false,
        PathBuf::new(),
        PathBuf::new(),
        TextReplacer::empty(),
        Some(Vec::new()),
        ZenzaiMode::off(),
        false,
        false,
        TypoCorrectionMode::Disabled,
        None,
    )
}

fn contains_word(result: &[LatticeNode], word: &str) -> bool {
    result.iter().any(|n| n.data.word == word)
}

/// `DicdataStoreTests.testLookupDicdata` の最初の一部と同じ確認を、`dicdata_store_with_dictionary_directory` で行う。
#[test]
fn dicdata_store_with_dictionary_directory_reads_the_dictionary() {
    let mut dicdata_store = dicdata_store_with_dictionary_directory(&dictionary_directory(), false);
    let mut c = ComposingText::new(0, Vec::new(), String::new());
    c.insert_str_at_cursor_position("ヘンカン", &InputStyle::Roman2Kana);
    let mut state = dicdata_store.prepare_state();
    let result = dicdata_store.lookup_dicdata(&c, Some(&(0, Some(2..4))), None, true, &mut state);
    assert!(!contains_word(&result, "変"));
    assert!(contains_word(&result, "変化"));
    assert!(contains_word(&result, "変換"));
}

/// `ConverterTests.testFullConversion` の最初の入力を、`converter_with_dictionary_directory`（読み込み済みの形も）で行う。
#[test]
fn converter_with_dictionary_directory_converts() {
    for preload in [false, true] {
        let mut converter = converter_with_dictionary_directory(&dictionary_directory(), preload);
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position(
            "あずーきーはしんじだいのきーぼーどあぷりです",
            &InputStyle::Direct,
        );
        let first = converter
            .request_candidates(&c, &request_options())
            .main_results
            .first()
            .map(|candidate| candidate.text.clone());
        assert_eq!(
            first.as_deref(),
            Some("azooKeyは新時代のキーボードアプリです")
        );
    }
}

/// `TextReplacerTests.testEmojiTextReplacer` と同じ確認を、`text_replacer_with_emoji_dictionary_file` で行う。
#[test]
fn text_replacer_with_emoji_dictionary_file_finds_emoji() {
    let text_replacer = text_replacer_with_emoji_dictionary_file(emoji_file());
    assert!(!text_replacer.is_empty());
    let search_result = text_replacer.get_search_result("カニ", &[ReplacementTarget::Emoji], false);
    assert_eq!(search_result.len(), 1);
    assert_eq!(search_result[0].query, "かに");
    assert_eq!(search_result[0].text, "🦀️");
}

/// 絵文字辞書のファイルが無いときは、元と同じく空の `TextReplacer`（エラーにも停止にもならない）。
#[test]
fn text_replacer_with_missing_emoji_file_is_empty() {
    let temp = TempDir::new("emoji");
    assert!(text_replacer_with_emoji_dictionary_file(temp.path().join("none.txt")).is_empty());
}

/// `AncoSession(defaultDictionaryRequestOptions:)` を、`anco_session_with_dictionary_directory` で行う
/// （`ScenarioTests` の入力の一部）。
#[test]
fn anco_session_with_dictionary_directory_converts() {
    let mut session = anco_session_with_dictionary_directory(
        &dictionary_directory(),
        request_options(),
        &AncoSessionOptions::default(),
    );
    session
        .execute(AncoSessionRequest::SetConfig {
            key: "inputStyle".to_owned(),
            value: "roman2kana".to_owned(),
        })
        .expect("inputStyle");
    for input in ["k", "y", "o", "u", "h", "a"] {
        session
            .execute(AncoSessionRequest::Input(input.to_owned()))
            .expect("input");
    }
    assert_eq!(session.composing_text().convert_target(), "きょうは");
    assert!(!session.last_candidates().is_empty());
}

#[test]
fn anco_session_options_defaults_match_swift() {
    let options = AncoSessionOptions::default();
    assert!(!options.preload_dictionary);
    assert_eq!(options.input_style, InputStyle::Direct);
    assert_eq!(options.display_top_n, 1);
    assert!(!options.debug_possible_nexts);
    assert!(options.user_dictionary_items.is_empty());
}

/// `@_exported public import KanaKanjiConverterModule` に当たる再エクスポートが同じ型を指す。
#[test]
fn re_exports_the_converter_module() {
    let _: fn(&Path, bool) -> KanaKanjiConverter = converter_with_dictionary_directory;
    let _: kana_kanji_converter_default_dictionary::kana_kanji_converter::PValue = 0.0_f32;
}
