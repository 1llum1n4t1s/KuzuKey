//! `InputManagement/InputPiece.swift`

use std::collections::BTreeSet;

use swift_utils::Character;

/// `InputPiece.Modifier`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Modifier {
    Shift,
}

/// `InputPiece`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum InputPiece {
    Character(Character),
    CompositionSeparator,
    Key {
        intention: Option<Character>,
        input: Character,
        modifiers: BTreeSet<Modifier>,
    },
}
