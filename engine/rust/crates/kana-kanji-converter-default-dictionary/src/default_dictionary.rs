//! `KanaKanjiConverterModuleWithDefaultDictionary.swift`・`AncoSession+DefaultDictionary.swift`
//!
//! Swift の `with_default_dictionary` 系は資源バンドルから場所を解決する（見つからないと `fatalError`）。
//! Rust の `*_with_default_*` は同じ解決をして [`DefaultDictionaryError`] を返す。
//! 配布物での置き場所が決まるまで、フォルダー・ファイルを引数で受け取る `*_with_dictionary_directory`・
//! `*_with_emoji_dictionary_file` も公開する。

use std::path::Path;

use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::session::{AncoSession, InputUserDictionaryItem};
use kana_kanji_converter::converter_api::{ConvertRequestOptions, KanaKanjiConverter};
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::input_management::InputStyle;

use crate::resource_bundle::{DefaultDictionaryError, ResourceBundle};

/// `DicdataStore.withDefaultDictionary(preloadDictionary:)`
///
/// # Errors
/// 資源バンドルが見つからないとき（元は `fatalError`）。
pub fn dicdata_store_with_default_dictionary(
    preload_dictionary: bool,
) -> Result<DicdataStore, DefaultDictionaryError> {
    let bundle = ResourceBundle::locate()?;
    Ok(dicdata_store_with_dictionary_directory(
        &bundle.dictionary_directory(),
        preload_dictionary,
    ))
}

/// `DicdataStore.withDefaultDictionary` の辞書のフォルダーを引数にした形（`.init(dictionaryURL:preloadDictionary:)`）。
#[must_use]
pub fn dicdata_store_with_dictionary_directory(
    dictionary_directory: &Path,
    preload_dictionary: bool,
) -> DicdataStore {
    DicdataStore::new(dictionary_directory, preload_dictionary)
}

/// `KanaKanjiConverter.withDefaultDictionary(preloadDictionary:)`
///
/// # Errors
/// 資源バンドルが見つからないとき（元は `fatalError`）。
pub fn converter_with_default_dictionary(
    preload_dictionary: bool,
) -> Result<KanaKanjiConverter, DefaultDictionaryError> {
    Ok(KanaKanjiConverter::new(
        dicdata_store_with_default_dictionary(preload_dictionary)?,
    ))
}

/// `KanaKanjiConverter.withDefaultDictionary` の辞書のフォルダーを引数にした形。
#[must_use]
pub fn converter_with_dictionary_directory(
    dictionary_directory: &Path,
    preload_dictionary: bool,
) -> KanaKanjiConverter {
    KanaKanjiConverter::new(dicdata_store_with_dictionary_directory(
        dictionary_directory,
        preload_dictionary,
    ))
}

/// `TextReplacer.withDefaultEmojiDictionary()`（Windows の分岐。`emoji_all_E16.0.txt`）
///
/// # Errors
/// 資源バンドルが見つからないとき（元は `fatalError`）。バンドルの中に絵文字辞書が無いときは
/// 元と同じく空の `TextReplacer` になり、エラーにはしない。
pub fn text_replacer_with_default_emoji_dictionary() -> Result<TextReplacer, DefaultDictionaryError>
{
    let bundle = ResourceBundle::locate()?;
    Ok(text_replacer_with_emoji_dictionary_file(
        bundle.emoji_dictionary_file(),
    ))
}

/// `TextReplacer.withDefaultEmojiDictionary` の絵文字辞書のファイルを引数にした形（`TextReplacer(emojiDataProvider:)`）。
#[must_use]
pub fn text_replacer_with_emoji_dictionary_file(
    emoji_dictionary_file: impl Into<std::path::PathBuf>,
) -> TextReplacer {
    let emoji_dictionary_file = emoji_dictionary_file.into();
    TextReplacer::new(move || emoji_dictionary_file)
}

/// `AncoSession.init(defaultDictionaryRequestOptions:...)` の `requestOptions` 以外の引数と、その既定値。
#[derive(Clone, Debug)]
pub struct AncoSessionOptions {
    /// `preloadDictionary`（既定 `false`）
    pub preload_dictionary: bool,
    /// `inputStyle`（既定 `.direct`）
    pub input_style: InputStyle,
    /// `displayTopN`（既定 1）
    pub display_top_n: isize,
    /// `debugPossibleNexts`（既定 `false`）
    pub debug_possible_nexts: bool,
    /// `userDictionaryItems`（既定は空）
    pub user_dictionary_items: Vec<InputUserDictionaryItem>,
}

impl Default for AncoSessionOptions {
    fn default() -> Self {
        Self {
            preload_dictionary: false,
            input_style: InputStyle::Direct,
            display_top_n: 1,
            debug_possible_nexts: false,
            user_dictionary_items: Vec::new(),
        }
    }
}

/// `AncoSession.init(defaultDictionaryRequestOptions:preloadDictionary:inputStyle:displayTopN:debugPossibleNexts:userDictionaryItems:)`
///
/// `view` は元と同じく既定の `"main"`。
///
/// # Errors
/// 資源バンドルが見つからないとき（元は `fatalError`）。
pub fn anco_session_with_default_dictionary(
    request_options: ConvertRequestOptions,
    options: &AncoSessionOptions,
) -> Result<AncoSession, DefaultDictionaryError> {
    let converter = converter_with_default_dictionary(options.preload_dictionary)?;
    Ok(anco_session_from_converter(
        converter,
        request_options,
        options,
    ))
}

/// `AncoSession.init(defaultDictionaryRequestOptions:...)` の辞書のフォルダーを引数にした形。
/// `options.preload_dictionary` は辞書の読み込みに使う。
#[must_use]
pub fn anco_session_with_dictionary_directory(
    dictionary_directory: &Path,
    request_options: ConvertRequestOptions,
    options: &AncoSessionOptions,
) -> AncoSession {
    anco_session_from_converter(
        converter_with_dictionary_directory(dictionary_directory, options.preload_dictionary),
        request_options,
        options,
    )
}

fn anco_session_from_converter(
    converter: KanaKanjiConverter,
    request_options: ConvertRequestOptions,
    options: &AncoSessionOptions,
) -> AncoSession {
    AncoSession::new(
        converter,
        request_options,
        options.input_style.clone(),
        options.display_top_n,
        "main",
        options.debug_possible_nexts,
        &options.user_dictionary_items,
    )
}
