//! `ConversionAlgorithms/Zenzai/Zenz/`

pub mod fixed_size_heap;
pub mod heap;
pub mod neural_runtime;
#[expect(
    clippy::module_inception,
    reason = "Swift のファイル名（Zenz.swift）に合わせる"
)]
pub mod zenz;
pub mod zenz_candidate_evaluator;
pub mod zenz_compatible_input_language_model_context;
pub mod zenz_context;
pub mod zenz_input_text_generator;
pub mod zenz_prompt_builder;
pub mod zenz_pure_greedy_decoder;
pub mod zenzai_typo_candidate_generator;

pub use fixed_size_heap::FixedSizeHeap;
pub use heap::{Heap, HeapOrd};

/// `String(decoding: bytes, as: UTF8.self)`（不正なバイト列は U+FFFD に置き換える）
pub(crate) fn utf8_lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `String(data: Data(bytes), encoding: .utf8)`（不正なバイト列は `nil`）
pub(crate) fn utf8_strict(bytes: &[u8]) -> Option<String> {
    String::from_utf8(bytes.to_vec()).ok()
}

/// Swift の `sorted(by:)` 相当の安定ソート。`are_in_increasing_order(a, b)` は `a` が `b` より先に並ぶ条件。
pub(crate) fn stable_sorted_by<T>(
    mut values: Vec<T>,
    are_in_increasing_order: impl Fn(&T, &T) -> bool,
) -> Vec<T> {
    values.sort_by(|a, b| {
        if are_in_increasing_order(a, b) {
            std::cmp::Ordering::Less
        } else if are_in_increasing_order(b, a) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    values
}
