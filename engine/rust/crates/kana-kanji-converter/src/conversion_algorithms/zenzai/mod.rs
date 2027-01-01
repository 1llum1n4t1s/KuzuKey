//! `ConversionAlgorithms/Zenzai/`
//!
//! 元の Windows ビルドは Zenzai のトレイトなしで、`Zenz/NeuralRuntime` は空の実装（モデルを読めない）。
//! 既定のビルドはそれと同じで、feature `zenzai` のときだけ llama.cpp でモデルを動かす。

mod all_zenzai;
pub mod sentence_model;
pub mod zenz;

pub use all_zenzai::{ZenzaiCache, word_split_by_model};
pub use sentence_model::{
    Sentence, SentenceModel, SentenceModelRef, SentenceRequest, SentenceWord, UserWord,
    conversion_count,
};

/// `Kana2Kanji.PrefixConstraint.FixedPrefix`: 先頭の決まっている部分。
/// モデルはこの表記を左文脈、この読みを入力済みとして扱い、評価しない。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FixedPrefix {
    /// `constraint` の先頭のうち、固定された表記の byte 数
    pub byte_count: usize,
    /// 入力 (カタカナ) の先頭のうち、その表記が読んだ文字数
    pub ruby_count: usize,
}

/// `Kana2Kanji.PrefixConstraint`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PrefixConstraint {
    pub constraint: Vec<u8>,
    pub has_eos: bool,
    pub ignore_memory_and_user_dictionary: bool,
    pub fixed_prefix: Option<FixedPrefix>,
    /// 学習・ユーザー辞書の語にも制約を掛けるか（本家に無い。ADR-068）
    pub covers_every_word: bool,
}

impl PrefixConstraint {
    /// `init(_:hasEOS:ignoreMemoryAndUserDictionary:fixedPrefix:)`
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

    /// 表記の全体が `text` になる経路だけを通す制約（本家に無い。ADR-068）
    #[must_use]
    pub fn whole_text(text: &str) -> Self {
        Self {
            covers_every_word: true,
            ..Self::new(text.as_bytes().to_vec(), true, false, None)
        }
    }

    /// `init(_ constraint: [UInt8])`（`hasEOS`・`ignoreMemoryAndUserDictionary` は false、`fixedPrefix` は nil）
    #[must_use]
    pub fn from_bytes(constraint: Vec<u8>) -> Self {
        Self::new(constraint, false, false, None)
    }

    /// `isEmpty`
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.constraint.is_empty() && !self.has_eos
    }
}
