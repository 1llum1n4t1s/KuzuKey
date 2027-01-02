use std::path::Path;

use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::session::{AncoSession, InputUserDictionaryItem};
use kana_kanji_converter::converter_api::{ConvertRequestOptions, KanaKanjiConverter};
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::input_management::InputStyle;

use crate::resource_bundle::{DefaultDictionaryError, ResourceBundle};

pub fn dicdata_store_with_default_dictionary(
    preload_dictionary: bool,
) -> Result<DicdataStore, DefaultDictionaryError> {
    let bundle = ResourceBundle::locate()?;
    Ok(dicdata_store_with_dictionary_directory(
        &bundle.dictionary_directory(),
        preload_dictionary,
    ))
}

#[must_use]
pub fn dicdata_store_with_dictionary_directory(
    dictionary_directory: &Path,
    preload_dictionary: bool,
) -> DicdataStore {
    DicdataStore::new(dictionary_directory, preload_dictionary)
}

pub fn converter_with_default_dictionary(
    preload_dictionary: bool,
) -> Result<KanaKanjiConverter, DefaultDictionaryError> {
    Ok(KanaKanjiConverter::new(
        dicdata_store_with_default_dictionary(preload_dictionary)?,
    ))
}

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

pub fn text_replacer_with_default_emoji_dictionary() -> Result<TextReplacer, DefaultDictionaryError>
{
    let bundle = ResourceBundle::locate()?;
    Ok(text_replacer_with_emoji_dictionary_file(
        bundle.emoji_dictionary_file(),
    ))
}

#[must_use]
pub fn text_replacer_with_emoji_dictionary_file(
    emoji_dictionary_file: impl Into<std::path::PathBuf>,
) -> TextReplacer {
    let emoji_dictionary_file = emoji_dictionary_file.into();
    TextReplacer::new(move || emoji_dictionary_file)
}

#[derive(Clone, Debug)]
pub struct AncoSessionOptions {
    pub preload_dictionary: bool,
    pub input_style: InputStyle,
    pub display_top_n: isize,
    pub debug_possible_nexts: bool,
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
