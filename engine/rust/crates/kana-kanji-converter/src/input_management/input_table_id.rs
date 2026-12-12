//! `InputManagement/InputTableID.swift`

use std::hash::{Hash, Hasher};

use swift_utils::nfc;

/// `InputTableID`。`TableName` の `String` は Swift と同じく正規等価で比べる。
#[derive(Clone, Debug)]
pub enum InputTableID {
    DefaultRomanToKana,
    DefaultAZIK,
    DefaultKanaJIS,
    DefaultKanaUS,
    Empty,
    TableName(String),
}

impl PartialEq for InputTableID {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::DefaultRomanToKana, Self::DefaultRomanToKana)
            | (Self::DefaultAZIK, Self::DefaultAZIK)
            | (Self::DefaultKanaJIS, Self::DefaultKanaJIS)
            | (Self::DefaultKanaUS, Self::DefaultKanaUS)
            | (Self::Empty, Self::Empty) => true,
            (Self::TableName(a), Self::TableName(b)) => nfc(a) == nfc(b),
            _ => false,
        }
    }
}

impl Eq for InputTableID {}

impl Hash for InputTableID {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        if let Self::TableName(name) = self {
            nfc(name).hash(state);
        }
    }
}
