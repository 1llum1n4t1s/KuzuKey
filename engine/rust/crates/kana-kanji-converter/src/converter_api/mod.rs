//! `Sources/KanaKanjiConverterModule/ConverterAPI/`

pub mod candidate;
pub mod conversion_result;
pub mod convert_request_options;
pub mod converter_behavior_semantics;
mod converter_candidates;
mod converter_process_result;
pub mod date_format;
mod era_table;
pub mod kana_kanji_converter;
pub mod keyboard_language;
pub mod random;
pub mod replacer;
pub mod session;
pub mod special_conversion;
pub mod spell_checker;
pub mod template_data;
pub mod util;
mod width_table;
pub mod width_transform;

pub use candidate::{Candidate, CandidateData, ClauseDataUnit, CompleteAction};
pub use conversion_result::ConversionResult;
pub use convert_request_options::{
    ConvertRequestOptions, PredictionMode, RequestQuery, TypoCorrectionMode, ZenzaiV2DependentMode,
    ZenzaiV3DependentMode, ZenzaiVersionDependentMode,
};
pub use converter_behavior_semantics::{ConverterBehaviorSemantics, ReplacementTarget};
pub use kana_kanji_converter::{ConversionSessionError, ConversionSessionID, KanaKanjiConverter};
pub use keyboard_language::KeyboardLanguage;
pub use spell_checker::SpellChecker;
