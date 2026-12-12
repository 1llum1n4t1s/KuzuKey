//! Rust port of `Sources/KanaKanjiConverterModule` (AzooKeyKanaKanjiConverter 6da8174)。
//!
//! モジュールは Swift のフォルダーに対応する（ADR-013）。wave 0 は `dictionary_management::entry` と
//! `input_management::input_tables`。

pub mod conversion_algorithms;
pub mod converter_api;
pub mod dictionary_management;
pub mod file_system;
pub mod input_management;

/// `PValue`: 確率（コスト）の型。元は iOS・tvOS が `Float16`、それ以外（Windows を含む）は `Float32`。
/// 移植の対象は Windows なので `f32`。
pub type PValue = f32;
