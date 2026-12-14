//! Swift の `Character`（書記素クラスタ 1 つ）に当たる型。

use std::borrow::Cow;
use std::fmt;
use std::hash::{Hash, Hasher};

use unicode_normalization::{IsNormalized, UnicodeNormalization, is_nfc_quick};
use unicode_segmentation::UnicodeSegmentation;

/// 正規等価（NFC）での比較に使う正規形を返す。
pub fn nfc(s: &str) -> Cow<'_, str> {
    if s.is_ascii() {
        return Cow::Borrowed(s);
    }
    match is_nfc_quick(s.chars()) {
        IsNormalized::Yes => Cow::Borrowed(s),
        _ => Cow::Owned(s.nfc().collect()),
    }
}

/// Swift の `String.uppercased()`（非 ASCII は 1 スカラーずつ `uppercaseMapping`）。
#[must_use]
pub fn swift_uppercased(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        crate::swift_unicode::push_uppercased(c, &mut out);
    }
    out
}

/// Swift の `String.lowercased()`（1 スカラーずつ `lowercaseMapping`。語末シグマの規則は無い）。
#[must_use]
pub fn swift_lowercased(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        crate::swift_unicode::push_lowercased(c, &mut out);
    }
    out
}

/// Swift の `Character`。書記素クラスタ 1 つを元のスカラー列のまま持つ。
///
/// `==`・`Hash` は正規等価（NFC）で比べる。`as_str` は元のスカラー列を返す。
#[derive(Clone)]
pub struct Character(String);

impl Character {
    /// ちょうど 1 つの書記素クラスタのときだけ `Some`。
    /// Swift の `Character("...")` は 0 個・2 個以上で停止するので、そこは `None` にする。
    #[must_use]
    pub fn new(s: &str) -> Option<Self> {
        let mut graphemes = s.graphemes(true);
        let first = graphemes.next()?;
        if graphemes.next().is_some() {
            return None;
        }
        Some(Self(first.to_owned()))
    }

    /// 1 スカラーは必ず 1 つの書記素クラスタになる。
    #[must_use]
    pub fn from_char(c: char) -> Self {
        Self(c.to_string())
    }

    /// 元のスカラー列。
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }

    /// `unicodeScalars.count`
    #[must_use]
    pub fn unicode_scalar_count(&self) -> usize {
        self.0.chars().count()
    }

    /// 比較用の NFC 形。
    #[must_use]
    pub fn nfc(&self) -> Cow<'_, str> {
        nfc(&self.0)
    }

    /// `Character.isLowercase`。
    ///
    /// 1 スカラーのときは Swift 6.4.3 で全スカラーを実測した表で判定する。
    /// 複数スカラーのときは Swift の式どおり「小文字化しても変わらず、かつ（大文字化で変わる、または小文字化で変わる）」。
    /// 式の第 2 項は第 1 項と排他なので、実質「小文字化で変わらず、大文字化で変わる」と等しい。
    #[must_use]
    pub fn is_lowercase(&self) -> bool {
        if let Some(c) = self.single_scalar() {
            return crate::swift_unicode::is_lowercase_scalar(c);
        }
        let lower = swift_lowercased(&self.0);
        let upper = swift_uppercased(&self.0);
        nfc(&self.0) == nfc(&lower) && (nfc(&self.0) != nfc(&upper) || nfc(&self.0) != nfc(&lower))
    }

    /// `Character.isUppercase`。複数スカラーのときは「大文字化しても変わらず、かつ小文字化で変わる」。
    #[must_use]
    pub fn is_uppercase(&self) -> bool {
        if let Some(c) = self.single_scalar() {
            return crate::swift_unicode::is_uppercase_scalar(c);
        }
        let lower = swift_lowercased(&self.0);
        let upper = swift_uppercased(&self.0);
        nfc(&self.0) == nfc(&upper) && nfc(&self.0) != nfc(&lower)
    }

    /// ちょうど 1 スカラーのときそのスカラー。
    fn single_scalar(&self) -> Option<char> {
        let mut scalars = self.0.chars();
        match (scalars.next(), scalars.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        }
    }

    /// `Character.uppercased()`
    #[must_use]
    pub fn uppercased(&self) -> String {
        swift_uppercased(&self.0)
    }

    /// `Character.lowercased()`
    #[must_use]
    pub fn lowercased(&self) -> String {
        swift_lowercased(&self.0)
    }

    /// ひらがな 1 スカラー（U+3041...U+3096）をカタカナにする。それ以外はそのまま。
    #[must_use]
    pub fn to_katakana(&self) -> Self {
        self.shift_single_scalar(0x3041..=0x3096, 96, true)
    }

    /// カタカナ 1 スカラー（U+30A1...U+30F6）をひらがなにする。それ以外はそのまま。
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
        // 範囲内の値を 96 動かした先はすべて有効なスカラー（かな）なので、失敗しない。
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

/// `Array(string)`: 文字列を書記素クラスタごとの `Character` に分ける。
#[must_use]
pub fn characters(s: &str) -> Vec<Character> {
    s.graphemes(true).map(|g| Character(g.to_owned())).collect()
}

/// `String.count`: 書記素クラスタの数。`characters(s).len()` と同じ値を、割り当てずに数える。
#[must_use]
pub fn character_count(s: &str) -> usize {
    s.graphemes(true).count()
}

/// `String.hasPrefix(_:)`: 書記素クラスタを 1 つずつ、`Character` の `==`（正規等価）と同じ規則で比べる。
#[must_use]
pub fn has_prefix_string(string: &str, prefix: &str) -> bool {
    let mut graphemes = string.graphemes(true);
    prefix.graphemes(true).all(|expected| {
        graphemes
            .next()
            .is_some_and(|actual| actual == expected || nfc(actual) == nfc(expected))
    })
}
