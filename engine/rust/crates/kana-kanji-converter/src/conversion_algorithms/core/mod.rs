//! `ConversionAlgorithms/Core/`: `Kana2Kanji` の変換の本体（`impl Kana2Kanji` だけを持つ）

mod full_input;
mod full_input_with_prefix_constraint;
mod prediction_processing;
mod prefix_completion;
mod suffix_replacement;
mod unchanged_input;
