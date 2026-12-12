//! `ConverterAPI/SpecialConversion/SpecialCandidateProvider.swift`

use super::super::{Candidate, ConvertRequestOptions, KanaKanjiConverter};
use crate::input_management::ComposingText;

/// `protocol SpecialCandidateProvider`
pub trait SpecialCandidateProvider: Send + Sync {
    /// `provideCandidates(converter:inputData:options:)`
    fn provide_candidates(
        &self,
        converter: &KanaKanjiConverter,
        input_data: &ComposingText,
        options: &ConvertRequestOptions,
    ) -> Vec<Candidate>;
}

/// `CalendarSpecialCandidateProvider`
#[derive(Clone, Copy, Debug, Default)]
pub struct CalendarSpecialCandidateProvider;

impl SpecialCandidateProvider for CalendarSpecialCandidateProvider {
    fn provide_candidates(
        &self,
        converter: &KanaKanjiConverter,
        input_data: &ComposingText,
        _options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        let mut result = converter.to_wareki_candidates(input_data);
        result.extend(converter.to_seireki_candidates(input_data));
        result
    }
}

/// `EmailAddressSpecialCandidateProvider`
#[derive(Clone, Copy, Debug, Default)]
pub struct EmailAddressSpecialCandidateProvider;

impl SpecialCandidateProvider for EmailAddressSpecialCandidateProvider {
    fn provide_candidates(
        &self,
        converter: &KanaKanjiConverter,
        input_data: &ComposingText,
        _options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        converter.to_email_address_candidates(input_data)
    }
}

/// `TypographySpecialCandidateProvider`
#[derive(Clone, Copy, Debug, Default)]
pub struct TypographySpecialCandidateProvider;

impl SpecialCandidateProvider for TypographySpecialCandidateProvider {
    fn provide_candidates(
        &self,
        converter: &KanaKanjiConverter,
        input_data: &ComposingText,
        _options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        converter.typographical_candidates(input_data)
    }
}

/// `UnicodeSpecialCandidateProvider`
#[derive(Clone, Copy, Debug, Default)]
pub struct UnicodeSpecialCandidateProvider;

impl SpecialCandidateProvider for UnicodeSpecialCandidateProvider {
    fn provide_candidates(
        &self,
        converter: &KanaKanjiConverter,
        input_data: &ComposingText,
        _options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        converter.unicode_candidates(input_data)
    }
}

/// `VersionSpecialCandidateProvider`
#[derive(Clone, Copy, Debug, Default)]
pub struct VersionSpecialCandidateProvider;

impl SpecialCandidateProvider for VersionSpecialCandidateProvider {
    fn provide_candidates(
        &self,
        converter: &KanaKanjiConverter,
        input_data: &ComposingText,
        options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        converter.to_version_candidate(input_data, options)
    }
}

/// `TimeExpressionSpecialCandidateProvider`
#[derive(Clone, Copy, Debug, Default)]
pub struct TimeExpressionSpecialCandidateProvider;

impl SpecialCandidateProvider for TimeExpressionSpecialCandidateProvider {
    fn provide_candidates(
        &self,
        converter: &KanaKanjiConverter,
        input_data: &ComposingText,
        _options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        converter.convert_to_time_expression(input_data)
    }
}

/// `CommaSeparatedNumberSpecialCandidateProvider`
#[derive(Clone, Copy, Debug, Default)]
pub struct CommaSeparatedNumberSpecialCandidateProvider;

impl SpecialCandidateProvider for CommaSeparatedNumberSpecialCandidateProvider {
    fn provide_candidates(
        &self,
        converter: &KanaKanjiConverter,
        input_data: &ComposingText,
        _options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        converter.comma_separated_number_candidates(input_data)
    }
}
