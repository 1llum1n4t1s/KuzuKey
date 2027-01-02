#[derive(Clone, Debug, Default)]
pub struct SpellChecker;

impl SpellChecker {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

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
