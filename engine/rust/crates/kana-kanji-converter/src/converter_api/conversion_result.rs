use super::Candidate;

#[derive(Clone, Debug, Default)]
pub struct ConversionResult {
    pub main_results: Vec<Candidate>,
    pub prediction_results: Vec<Candidate>,
    pub english_prediction_results: Vec<Candidate>,
    pub first_clause_results: Vec<Candidate>,
}

impl ConversionResult {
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
