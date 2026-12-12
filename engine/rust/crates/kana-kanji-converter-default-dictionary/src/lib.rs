//! Rust port of `Sources/KanaKanjiConverterModuleWithDefaultDictionary`（AzooKeyKanaKanjiConverter 6da8174）。
//!
//! 元の Swift は標準辞書と絵文字辞書を `Bundle.module`（SwiftPM が作る資源バンドル）から探す。
//! Windows の分岐（`#else`）だけを移した。各モジュールの対応は次のとおり。
//!
//! - `resource_bundle`: `Bundle.module` の解決（Windows で Swift 6.4.3 を実測して合わせた）。
//! - `default_dictionary`: `DicdataStore.withDefaultDictionary`・`KanaKanjiConverter.withDefaultDictionary`・
//!   `TextReplacer.withDefaultEmojiDictionary`・`AncoSession.init(defaultDictionaryRequestOptions:...)`。
//!   Swift の拡張メソッドは Rust では自由関数になる。
//!
//! 元と違う点: 資源バンドルが見つからないとき、Swift は `fatalError` で止まる。Rust は
//! [`DefaultDictionaryError`] を返す（DLL から呼ばれる側で、プロセスごと落とさないため）。

pub mod default_dictionary;
pub mod resource_bundle;

pub use default_dictionary::{
    AncoSessionOptions, anco_session_with_default_dictionary,
    anco_session_with_dictionary_directory, converter_with_default_dictionary,
    converter_with_dictionary_directory, dicdata_store_with_default_dictionary,
    dicdata_store_with_dictionary_directory, text_replacer_with_default_emoji_dictionary,
    text_replacer_with_emoji_dictionary_file,
};
pub use resource_bundle::{DefaultDictionaryError, ResourceBundle};

/// `@_exported public import KanaKanjiConverterModule`
pub use kana_kanji_converter;
