use crate::argument_parser::ParsedValues;
use crate::evaluate_command::parse_input_file;
use crate::{CliError, Environment, Io};

fn url_is_nil(text: &str) -> bool {
    text.is_empty() || (text.starts_with('[') && text.len() > 1 && !text.contains(']'))
}

pub fn run(values: &ParsedValues, env: &Environment, io: &mut Io<'_>) -> Result<(), CliError> {
    parse_input_file(values.string("input_file").unwrap_or_default())?;
    env.dictionary_directory()?;
    if url_is_nil(values.string("zenz").unwrap_or_default()) {
        return Err(CliError::Failure(
            "Fatal error: Unexpectedly found nil while unwrapping an Optional value (--zenz)"
                .to_owned(),
        ));
    }
    io.print("Failed to initialize zenz model");
    Ok(())
}
