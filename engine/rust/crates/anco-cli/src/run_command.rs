//! `Sources/CliTool/Subcommands/RunCommand.swift`

use kana_kanji_converter::converter_api::session::{
    AncoSession, AncoSessionRequest, InputUserDictionaryItem, SessionError,
};
use kana_kanji_converter_default_dictionary::{
    AncoSessionOptions, anco_session_with_dictionary_directory,
};
use swift_utils::number_description::{double_description, float_description};

use crate::argument_parser::ParsedValues;
use crate::foundation::{FileOperation, absolute_path, bold, localized_description};
use crate::options::SharedConversionOptions;
use crate::{CliError, Environment, Io};

/// `SessionError.errorDescription`（元はファイルの誤りを `localizedDescription` で出し、パスは `URL.path`）
#[must_use]
pub fn session_error_text(error: &SessionError) -> String {
    let path_of = |path: &std::path::Path| absolute_path(&path.to_string_lossy());
    match error {
        SessionError::UserDictionaryFileReadFailed(path, io_error) => format!(
            "Failed to read user dictionary file at {}: {}",
            path_of(path),
            localized_description(io_error, FileOperation::Read)
        ),
        SessionError::UserDictionaryDecodeFailed(path, _) => format!(
            "Failed to decode user dictionary file at {}: The data couldn’t be read because it isn’t in the correct format.",
            path_of(path)
        ),
        SessionError::HistoryDumpFailed(path, io_error) => format!(
            "Failed to dump command history to {}: {}",
            path_of(path),
            localized_description(io_error, FileOperation::Write)
        ),
        other => other.to_string(),
    }
}

/// `SharedConversionOptions.parseUserDictionaryItems()`
pub fn parse_user_dictionary_items(
    options: &SharedConversionOptions,
) -> Result<Vec<InputUserDictionaryItem>, CliError> {
    let path = options
        .config_user_dictionary
        .as_ref()
        .map(std::path::PathBuf::from);
    AncoSession::parse_user_dictionary_items(path.as_deref())
        .map_err(|error| CliError::Failure(session_error_text(&error)))
}

pub fn run(values: &ParsedValues, env: &Environment, io: &mut Io<'_>) -> Result<(), CliError> {
    let options = SharedConversionOptions::from_values(values);
    let request = options.make_request_options(env)?;
    let user_dictionary_items = parse_user_dictionary_items(&options)?;
    let session_options = AncoSessionOptions {
        input_style: options.input_style(),
        display_top_n: options.display_top_n()?,
        user_dictionary_items,
        ..AncoSessionOptions::default()
    };
    let mut session = anco_session_with_dictionary_directory(
        &env.dictionary_directory()?,
        request.options,
        &session_options,
    );
    let input = values.string("input").unwrap_or_default().to_owned();
    let result = session
        .execute(AncoSessionRequest::Input(input))
        .map_err(|error| CliError::Failure(session_error_text(&error)))?;

    for candidate in &result.displayed_candidates {
        if options.report_score {
            io.print(&format!(
                "{} {} {}",
                candidate.text,
                bold("score:"),
                float_description(candidate.value)
            ));
        } else {
            io.print(&candidate.text);
        }
    }
    if let Some(entropy) = result.entropy {
        io.print(&format!(
            "{} {}",
            bold("Entropy:"),
            double_description(entropy)
        ));
    }
    Ok(())
}
