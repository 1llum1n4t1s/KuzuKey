//! `Sources/KanaKanjiConverterModule/ConversionAlgorithms/`（`Zenzai/` を除く）
//!
//! `Zenzai/` は別の担当。`zenzai` モジュールには `Kana2Kanji` の変換が使う `PrefixConstraint` だけを仮置きしている。

mod core;
pub mod kana2kanji;
pub mod lattice;
pub mod lattice_node;
pub mod post_composition_prediction_candidate;
pub mod prediction;
pub mod registered_node;
mod trap;
pub mod zenzai;

pub use kana2kanji::Kana2Kanji;
pub use lattice::{
    DualIndex, Lattice, LatticeDualIndexMap, LatticeIndex, LatticeNodeArray, LatticeRange,
};
pub use lattice_node::{LatticeNode, LatticeNodeRef};
pub use post_composition_prediction_candidate::{
    PostCompositionPredictionCandidate, PredictionType,
};
pub use prediction::{
    PredictiveInputCacheContext, PredictiveInputCacheEntry, PredictiveInputSource,
    StablePredictionCandidateCacheEntry,
};
pub use registered_node::{RegisteredNode, RegisteredNodePayload};
