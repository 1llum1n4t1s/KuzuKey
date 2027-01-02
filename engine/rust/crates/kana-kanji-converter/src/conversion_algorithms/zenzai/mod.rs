mod all_zenzai;
pub mod sentence_model;
pub mod zenz;

pub use all_zenzai::{ZenzaiCache, word_split_by_model};
pub use sentence_model::{
    Sentence, SentenceModel, SentenceModelRef, SentenceRequest, SentenceWord, UserWord,
    conversion_count,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FixedPrefix {
    pub byte_count: usize,
    pub ruby_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PrefixConstraint {
    pub constraint: Vec<u8>,
    pub has_eos: bool,
    pub ignore_memory_and_user_dictionary: bool,
    pub fixed_prefix: Option<FixedPrefix>,
    pub covers_every_word: bool,
}

impl PrefixConstraint {
    #[must_use]
    pub fn new(
        constraint: Vec<u8>,
        has_eos: bool,
        ignore_memory_and_user_dictionary: bool,
        fixed_prefix: Option<FixedPrefix>,
    ) -> Self {
        Self {
            constraint,
            has_eos,
            ignore_memory_and_user_dictionary,
            fixed_prefix,
            covers_every_word: false,
        }
    }

    #[must_use]
    pub fn whole_text(text: &str) -> Self {
        Self {
            covers_every_word: true,
            ..Self::new(text.as_bytes().to_vec(), true, false, None)
        }
    }

    #[must_use]
    pub fn from_bytes(constraint: Vec<u8>) -> Self {
        Self::new(constraint, false, false, None)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.constraint.is_empty() && !self.has_eos
    }
}
