//! `ConverterAPI/KeyboardLanguage.swift`

/// `enum KeyboardLanguage: String`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyboardLanguage {
    EnUS,
    JaJP,
    ElGR,
    None,
}

impl KeyboardLanguage {
    /// `rawValue`
    #[must_use]
    pub const fn raw_value(self) -> &'static str {
        match self {
            Self::EnUS => "en_US",
            Self::JaJP => "ja_JP",
            Self::ElGR => "el_GR",
            Self::None => "none",
        }
    }

    /// `init?(rawValue:)`
    #[must_use]
    pub fn from_raw_value(raw_value: &str) -> Option<Self> {
        match raw_value {
            "en_US" => Some(Self::EnUS),
            "ja_JP" => Some(Self::JaJP),
            "el_GR" => Some(Self::ElGR),
            "none" => Some(Self::None),
            _ => None,
        }
    }
}
