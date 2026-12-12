//! `Entry/DicdataElement.swift`

use std::hash::{Hash, Hasher};
use std::ops::{BitAnd, BitOr, BitOrAssign};

use swift_utils::nfc;
use swift_utils::number_description::float_description;

use super::cid_data::CIDData;
use super::mid_data::MIDData;
use crate::PValue;

/// `struct DicdataElementMetadata: OptionSet`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DicdataElementMetadata {
    raw_value: u32,
}

impl DicdataElementMetadata {
    /// `static let empty`
    pub const EMPTY: Self = Self { raw_value: 0 };
    /// 学習データから得られた候補にはこのフラグを立てる
    pub const IS_LEARNED: Self = Self { raw_value: 1 << 0 };
    /// ユーザ辞書から得られた候補にはこのフラグを立てる
    pub const IS_FROM_USER_DICTIONARY: Self = Self { raw_value: 1 << 1 };

    #[must_use]
    pub const fn new(raw_value: u32) -> Self {
        Self { raw_value }
    }

    #[must_use]
    pub const fn raw_value(self) -> u32 {
        self.raw_value
    }

    /// `contains(_:)`: 渡したフラグがすべて立っているか（空集合は常に含まれる）。
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.raw_value & other.raw_value == other.raw_value
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.raw_value == 0
    }

    /// `insert(_:)`
    pub const fn insert(&mut self, other: Self) {
        self.raw_value |= other.raw_value;
    }

    /// `remove(_:)`
    pub const fn remove(&mut self, other: Self) {
        self.raw_value &= !other.raw_value;
    }
}

impl BitOr for DicdataElementMetadata {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self {
            raw_value: self.raw_value | rhs.raw_value,
        }
    }
}

impl BitOrAssign for DicdataElementMetadata {
    fn bitor_assign(&mut self, rhs: Self) {
        self.raw_value |= rhs.raw_value;
    }
}

impl BitAnd for DicdataElementMetadata {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self {
        Self {
            raw_value: self.raw_value & rhs.raw_value,
        }
    }
}

/// `struct DicdataElement`: 辞書の 1 項目。
///
/// `==` は `base_value`・`adjust` を比べない。`Hash` は `mid` を使わない（元のまま）。
#[derive(Clone, Debug)]
pub struct DicdataElement {
    pub word: String,
    pub ruby: String,
    pub lcid: i64,
    pub rcid: i64,
    pub mid: i64,
    /// 元では internal の `baseValue`。
    pub base_value: PValue,
    pub adjust: PValue,
    pub metadata: DicdataElementMetadata,
}

impl DicdataElement {
    /// `static let BOSData`
    #[must_use]
    pub fn bos_data() -> Self {
        Self::with_cid(
            String::new(),
            String::new(),
            CIDData::Bos.cid(),
            MIDData::Bos.mid(),
            0.0,
            0.0,
            DicdataElementMetadata::EMPTY,
        )
    }

    /// `static let EOSData`
    #[must_use]
    pub fn eos_data() -> Self {
        Self::with_cid(
            String::new(),
            String::new(),
            CIDData::Eos.cid(),
            MIDData::Eos.mid(),
            0.0,
            0.0,
            DicdataElementMetadata::EMPTY,
        )
    }

    /// `init(word:ruby:lcid:rcid:mid:value:adjust:metadata:)`
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "Swift の init と同じ引数を同じ順で受ける"
    )]
    pub fn new(
        word: impl Into<String>,
        ruby: impl Into<String>,
        lcid: i64,
        rcid: i64,
        mid: i64,
        value: PValue,
        adjust: PValue,
        metadata: DicdataElementMetadata,
    ) -> Self {
        Self {
            word: word.into(),
            ruby: ruby.into(),
            lcid,
            rcid,
            mid,
            base_value: value,
            adjust,
            metadata,
        }
    }

    /// `init(word:ruby:cid:mid:value:adjust:metadata:)`: 左右の文脈 ID が同じ。
    #[must_use]
    pub fn with_cid(
        word: impl Into<String>,
        ruby: impl Into<String>,
        cid: i64,
        mid: i64,
        value: PValue,
        adjust: PValue,
        metadata: DicdataElementMetadata,
    ) -> Self {
        Self::new(word, ruby, cid, cid, mid, value, adjust, metadata)
    }

    /// `init(ruby:cid:mid:value:adjust:metadata:)`: `word` を `ruby` と同じにする。
    #[must_use]
    pub fn from_ruby(
        ruby: impl Into<String>,
        cid: i64,
        mid: i64,
        value: PValue,
        adjust: PValue,
        metadata: DicdataElementMetadata,
    ) -> Self {
        let ruby = ruby.into();
        Self::with_cid(ruby.clone(), ruby, cid, mid, value, adjust, metadata)
    }

    /// `consuming func adjustedData(_:)`
    #[must_use]
    pub fn adjusted_data(mut self, adjust_value: PValue) -> Self {
        self.adjust += adjust_value;
        self
    }

    /// `func value()`: `min(.zero, baseValue + adjust)`。
    /// Swift の `min(x, y)` は `y < x ? y : x` なので、NaN と `-0.0` は `0.0` になる。
    #[must_use]
    pub fn value(&self) -> PValue {
        let sum = self.base_value + self.adjust;
        if sum < 0.0 { sum } else { 0.0 }
    }

    /// `debugDescription`
    #[must_use]
    pub fn debug_description(&self) -> String {
        format!(
            "(ruby: {}, word: {}, cid: ({}, {}), mid: {}, value: {}+{}={}, metadata: (isLearned: {}, isFromUserDictionary: {}))",
            self.ruby,
            self.word,
            self.lcid,
            self.rcid,
            self.mid,
            float_description(self.base_value),
            float_description(self.adjust),
            float_description(self.value()),
            self.metadata.contains(DicdataElementMetadata::IS_LEARNED),
            self.metadata
                .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY),
        )
    }
}

/// Swift の `String ==` は正規等価（NFC）で比べる。
fn same_string(a: &str, b: &str) -> bool {
    a == b || nfc(a) == nfc(b)
}

impl PartialEq for DicdataElement {
    fn eq(&self, other: &Self) -> bool {
        same_string(&self.word, &other.word)
            && same_string(&self.ruby, &other.ruby)
            && self.lcid == other.lcid
            && self.mid == other.mid
            && self.rcid == other.rcid
            && self.metadata == other.metadata
    }
}

impl Eq for DicdataElement {}

impl Hash for DicdataElement {
    fn hash<H: Hasher>(&self, state: &mut H) {
        nfc(&self.word).hash(state);
        nfc(&self.ruby).hash(state);
        self.lcid.hash(state);
        self.rcid.hash(state);
        self.metadata.hash(state);
    }
}
