//! `ConverterAPI/SpellChecker.swift`
//!
//! 元は OS の補完器（iOS: `UITextChecker`、macOS: `NSSpellChecker`）を使い、それ以外（Windows を含む）では
//! `completions = nil`。結果を `NSCache` に入れるが、nil を覚えるだけで挙動は変わらないので持たない。

/// `final class SpellChecker`
#[derive(Clone, Debug, Default)]
pub struct SpellChecker;

impl SpellChecker {
    /// `init()`
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// `completions(forPartialWordRange:in:language:)`（Windows では常に nil）
    #[must_use]
    pub fn completions(
        &self,
        _partial_word_range: (usize, usize),
        _string: &str,
        _language: &str,
    ) -> Option<Vec<String>> {
        None
    }
}
