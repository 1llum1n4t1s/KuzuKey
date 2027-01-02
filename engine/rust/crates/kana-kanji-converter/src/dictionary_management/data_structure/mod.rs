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

#[must_use]
pub fn compare_characters(a: &Character, b: &Character) -> Ordering {
    a.nfc().as_bytes().cmp(b.nfc().as_bytes())
}
