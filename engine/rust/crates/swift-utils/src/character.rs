use std::borrow::Cow;
use std::fmt;
use std::hash::{Hash, Hasher};

use unicode_normalization::{IsNormalized, UnicodeNormalization, is_nfc_quick};
use unicode_segmentation::UnicodeSegmentation;

pub fn nfc(s: &str) -> Cow<'_, str> {
    if s.is_ascii() {
        return Cow::Borrowed(s);
    }
    match is_nfc_quick(s.chars()) {
        IsNormalized::Yes => Cow::Borrowed(s),
        _ => Cow::Owned(s.nfc().collect()),
    }
}

#[must_use]
pub fn swift_uppercased(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        crate::swift_unicode::push_uppercased(c, &mut out);
    }
    out
}

#[must_use]
pub fn swift_lowercased(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        crate::swift_unicode::push_lowercased(c, &mut out);
    }
    out
}

#[derive(Clone)]
pub struct Character(String);

impl Character {
    #[must_use]
    pub fn new(s: &str) -> Option<Self> {
        let mut graphemes = s.graphemes(true);
        let first = graphemes.next()?;
        if graphemes.next().is_some() {
            return None;
        }
        Some(Self(first.to_owned()))
    }

    #[must_use]
    pub fn from_char(c: char) -> Self {
        Self(c.to_string())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }

    #[must_use]
    pub fn unicode_scalar_count(&self) -> usize {
        self.0.chars().count()
    }

    #[must_use]
    pub fn nfc(&self) -> Cow<'_, str> {
        nfc(&self.0)
    }

    #[must_use]
    pub fn is_lowercase(&self) -> bool {
        if let Some(c) = self.single_scalar() {
            return crate::swift_unicode::is_lowercase_scalar(c);
        }
        let lower = swift_lowercased(&self.0);
        let upper = swift_uppercased(&self.0);
        nfc(&self.0) == nfc(&lower) && (nfc(&self.0) != nfc(&upper) || nfc(&self.0) != nfc(&lower))
    }

    #[must_use]
    pub fn is_uppercase(&self) -> bool {
        if let Some(c) = self.single_scalar() {
            return crate::swift_unicode::is_uppercase_scalar(c);
        }
        let lower = swift_lowercased(&self.0);
        let upper = swift_uppercased(&self.0);
        nfc(&self.0) == nfc(&upper) && nfc(&self.0) != nfc(&lower)
    }

    fn single_scalar(&self) -> Option<char> {
        let mut scalars = self.0.chars();
        match (scalars.next(), scalars.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        }
    }

    #[must_use]
    pub fn uppercased(&self) -> String {
        swift_uppercased(&self.0)
    }

    #[must_use]
    pub fn lowercased(&self) -> String {
        swift_lowercased(&self.0)
    }

    #[must_use]
    pub fn to_katakana(&self) -> Self {
        self.shift_single_scalar(0x3041..=0x3096, 96, true)
    }

    #[must_use]
    pub fn to_hiragana(&self) -> Self {
        self.shift_single_scalar(0x30A1..=0x30F6, 96, false)
    }

    fn shift_single_scalar(
        &self,
        range: std::ops::RangeInclusive<u32>,
        delta: u32,
        up: bool,
    ) -> Self {
        let mut scalars = self.0.chars();
        let (Some(scalar), None) = (scalars.next(), scalars.next()) else {
            return self.clone();
        };
        let value = u32::from(scalar);
        if !range.contains(&value) {
            return self.clone();
        }
        let shifted = if up { value + delta } else { value - delta };
        char::from_u32(shifted).map_or_else(|| self.clone(), Self::from_char)
    }
}

impl PartialEq for Character {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0 || nfc(&self.0) == nfc(&other.0)
    }
}

impl Eq for Character {}

impl Hash for Character {
    fn hash<H: Hasher>(&self, state: &mut H) {
        nfc(&self.0).hash(state);
    }
}

impl fmt::Debug for Character {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Character({:?})", self.0)
    }
}

impl fmt::Display for Character {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[must_use]
pub fn characters(s: &str) -> Vec<Character> {
    s.graphemes(true).map(|g| Character(g.to_owned())).collect()
}

#[must_use]
pub fn character_count(s: &str) -> usize {
    s.graphemes(true).count()
}

#[must_use]
pub fn has_prefix_string(string: &str, prefix: &str) -> bool {
    let mut graphemes = string.graphemes(true);
    prefix.graphemes(true).all(|expected| {
        graphemes
            .next()
            .is_some_and(|actual| actual == expected || nfc(actual) == nfc(expected))
    })
}
