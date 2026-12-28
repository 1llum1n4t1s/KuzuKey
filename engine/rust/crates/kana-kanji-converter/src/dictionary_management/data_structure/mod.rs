//! `Sources/KanaKanjiConverterModule/DictionaryManagement/DataStructure/`
//!
//! LOUDS（`louds.rs`）、ファイルの読み込み（`loading.rs`、元の `extension LOUDS.swift`）、
//! 辞書の書き出し（`dictionary_builder.rs`）。

mod dictionary_builder;
mod loading;
mod louds;
mod trap;

use std::cmp::Ordering;

use swift_utils::Character;

pub use dictionary_builder::{
    DictionaryBuilder, Loudstxt3Builder, Loudstxt3Group, Loudstxt3Item, Row,
};
pub use loading::LoudsFiles;
pub use louds::{Louds, MovingTowardPrefixSearchHelper};

/// Swift の `Character` の `<`。文字列としての比較（NFC にそろえたスカラー値の辞書順）。
///
/// `swift_utils::Character` には `Ord` が無いので、ここで用意する。
#[must_use]
pub fn compare_characters(a: &Character, b: &Character) -> Ordering {
    a.nfc().as_bytes().cmp(b.nfc().as_bytes())
}
