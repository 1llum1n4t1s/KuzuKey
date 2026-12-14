//! Rust port of `Sources/SwiftUtils` (AzooKeyKanaKanjiConverter 6da8174).
//!
//! Swift の `Character`（書記素クラスタ）は [`Character`] として表し、`==` と `Hash` は
//! Swift と同じく正規等価（NFC）で比べる。

pub mod array_utils;
pub mod character;
pub mod character_utils;
pub mod data_utils;
pub mod debug;
pub mod float_parse;
pub mod number_description;
pub mod stdout;
pub mod string_utils;
pub mod swift_unicode;
mod swift_unicode_tables;
pub mod with_mutable_value;

pub use character::{Character, character_count, characters, has_prefix_string, nfc};
pub use character_utils::CharacterUtils;
pub use string_utils::StringUtils;
pub use with_mutable_value::with_mutable_value;
