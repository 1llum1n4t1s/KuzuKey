//! `ConverterAPI/SpecialConversion/`

mod calendar_candidate;
mod comma_separated_number;
mod email_address;
mod roman_typographys;
mod special_candidate_provider;
mod time_expression;
mod unicode;
mod version_candidate;

pub use special_candidate_provider::{
    CalendarSpecialCandidateProvider, CommaSeparatedNumberSpecialCandidateProvider,
    EmailAddressSpecialCandidateProvider, SpecialCandidateProvider,
    TimeExpressionSpecialCandidateProvider, TypographySpecialCandidateProvider,
    UnicodeSpecialCandidateProvider, VersionSpecialCandidateProvider,
};
