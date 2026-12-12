//! `ConverterAPI/ConversionResult.swift`

use super::Candidate;

/// `struct ConversionResult`
#[derive(Clone, Debug, Default)]
pub struct ConversionResult {
    /// 変換候補欄にこのままの順で並べることのできる候補
    pub main_results: Vec<Candidate>,
    /// 入力中の予測変換候補（日本語）
    pub prediction_results: Vec<Candidate>,
    /// 入力中の英語予測変換候補（`requireEnglishPrediction`由来）
    pub english_prediction_results: Vec<Candidate>,
    /// 変換候補のうち最初の文節を変換したもの
    pub first_clause_results: Vec<Candidate>,
}

impl ConversionResult {
    /// `init(mainResults:predictionResults:englishPredictionResults:firstClauseResults:)`
    #[must_use]
    pub fn new(
        main_results: Vec<Candidate>,
        prediction_results: Vec<Candidate>,
        english_prediction_results: Vec<Candidate>,
        first_clause_results: Vec<Candidate>,
    ) -> Self {
        Self {
            main_results,
            prediction_results,
            english_prediction_results,
            first_clause_results,
        }
    }
}
