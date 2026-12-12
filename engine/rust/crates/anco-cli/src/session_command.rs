//! `Sources/CliTool/Subcommands/SessionCommand.swift`

use std::io::BufRead;
use std::path::Path;

use kana_kanji_converter::converter_api::Candidate;
use kana_kanji_converter::converter_api::session::{
    Action, AncoSessionRequest, ExecutionResult, TypoCorrectionResult,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter_default_dictionary::{
    AncoSessionOptions, anco_session_with_dictionary_directory,
};
use swift_utils::characters;
use swift_utils::number_description::{double_description, float_description};

use crate::argument_parser::ParsedValues;
use crate::foundation::{FileOperation, bold, cocoa_error_description};
use crate::options::SharedConversionOptions;
use crate::run_command::{parse_user_dictionary_items, session_error_text};
use crate::{CliError, Environment, Io};

const PROMPT: &str = "== Type :q to end session, type :d to delete character, type :c to stop composition. For other commands, type :h ==";

/// `TypoCorrection` の使い方（`:h` の末尾に足す行）
const TYPO_HELP: &str = ":tc [n] [beam=N] [top_k=N] [max_steps=N] [alpha=F] [beta=F] [gamma=F] - typo correction candidates (LM + channel)";

/// `CharacterSet.newlines`
fn is_newline(c: char) -> bool {
    matches!(c, '\u{0A}'..='\u{0D}' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// `loadReplayInputs()`
fn load_replay_inputs(path: &str) -> Result<Vec<String>, CliError> {
    let text = kana_kanji_converter::file_system::read_to_string_utf8(Path::new(path)).map_err(
        |error| {
            CliError::Failure(cocoa_error_description(
                &error,
                FileOperation::Read,
                path,
                true,
            ))
        },
    )?;
    let mut inputs: Vec<String> = text
        .split(is_newline)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    inputs.push(":q".to_owned());
    Ok(inputs)
}

/// `readLine(strippingNewline: true)`。入力の終わりは `None`。
fn read_line(stdin: &mut dyn BufRead) -> Option<String> {
    let mut bytes = Vec::new();
    match stdin.read_until(b'\n', &mut bytes) {
        Ok(0) | Err(_) => None,
        Ok(_) => {
            if bytes.last() == Some(&b'\n') {
                bytes.pop();
                if bytes.last() == Some(&b'\r') {
                    bytes.pop();
                }
            }
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
    }
}

fn learning_type_name(learning_type: LearningType) -> &'static str {
    match learning_type {
        LearningType::InputAndOutput => "inputAndOutput",
        LearningType::OnlyOutput => "onlyOutput",
        LearningType::Nothing => "nothing",
    }
}

fn print_candidates(io: &mut Io<'_>, candidates: &[Candidate], report_score: bool) {
    for (index, candidate) in candidates.iter().enumerate() {
        if report_score {
            io.print(&format!(
                "{}. {} {} {}",
                bold(&index.to_string()),
                candidate.text,
                bold("score:"),
                float_description(candidate.value)
            ));
        } else {
            io.print(&format!("{}. {}", bold(&index.to_string()), candidate.text));
        }
    }
}

/// `contextualInputDisplay(_:)`
fn contextual_input_display(result: &ExecutionResult) -> String {
    let text = characters(result.composing_text.convert_target());
    let cursor = usize::try_from(result.composing_text.convert_target_cursor_position())
        .unwrap_or(0)
        .min(text.len());
    let join = |part: &[swift_utils::Character]| -> String {
        part.iter().map(swift_utils::Character::as_str).collect()
    };
    let (left, right) = text.split_at_checked(cursor).unwrap_or((&text, &[]));
    let (left, right) = (join(left), join(right));
    if left.is_empty() && right.is_empty() {
        format!("{}|{}", result.left_side_context, result.right_side_context)
    } else {
        format!(
            "{}[{left}|{right}]{}",
            result.left_side_context, result.right_side_context
        )
    }
}

/// `printResult(_:)`
fn print_result(io: &mut Io<'_>, result: &ExecutionResult, report_score: bool) {
    match result.action {
        Action::Quit => {}
        Action::HelpRequested => {
            if let Some(message) = &result.message {
                io.print(message);
            }
            io.print(TYPO_HELP);
        }
        Action::StateCleared | Action::Saved => {
            if let Some(message) = &result.message {
                io.print(message);
            }
        }
        Action::ConfigUpdated => {
            if matches!(&result.submitted_command, AncoSessionRequest::SetConfig { key, .. } if key == "view")
            {
                print_candidates(io, &result.displayed_candidates, report_score);
            } else if let Some(message) = &result.message {
                io.print(message);
            }
        }
        Action::PageUpdated => print_candidates(io, &result.displayed_candidates, report_score),
        Action::CandidatesUpdated => {
            if let Some(message) = &result.message {
                io.print(message);
            }
            if let Some(time) = result.predictive_input_time {
                io.print(&format!(
                    "{} {}",
                    bold("Time (ip):"),
                    double_description(time)
                ));
            }
            io.print(&contextual_input_display(result));
            print_candidates(io, &result.displayed_candidates, report_score);
            if let Some(entropy) = result.entropy {
                io.print(&format!(
                    "{} {}",
                    bold("Entropy:"),
                    double_description(entropy)
                ));
            }
            if let Some(time) = result.elapsed_time {
                io.print(&format!("{} {}", bold("Time:"), double_description(time)));
            }
        }
        Action::NoAction => {
            if let Some(message) = &result.message {
                io.print(message);
            }
            io.print(&contextual_input_display(result));
        }
    }
}

/// `printTypoCorrectionResult(_:)`
fn print_typo_correction_result(io: &mut Io<'_>, result: &TypoCorrectionResult) {
    if result.candidates.is_empty() {
        io.print("No typo correction candidate found.");
    } else {
        for (index, candidate) in result.candidates.iter().enumerate() {
            io.print(&format!(
                "{}. {} {} {} {} {} {} {} {} {} {} {}",
                bold(&index.to_string()),
                candidate.corrected_input,
                bold("score:"),
                float_description(candidate.score),
                bold("lm:"),
                float_description(candidate.lm_score),
                bold("channel:"),
                float_description(candidate.channel_cost),
                bold("prom:"),
                float_description(candidate.prominence),
                bold("text:"),
                candidate.converted_text
            ));
        }
    }
    io.print(&format!(
        "{} {}",
        bold("Time (tc):"),
        double_description(result.elapsed_time)
    ));
}

pub fn run(values: &ParsedValues, env: &Environment, io: &mut Io<'_>) -> Result<(), CliError> {
    let options = SharedConversionOptions::from_values(values);
    if options.zenz_v2 {
        io.print(&bold("We strongly recommend to use zenz-v3 models"));
    }
    if !options.zenz_weight_path.is_empty() && !options.zenz_v2 && !options.zenz_v3 {
        io.print("zenz version is not specified. By default, zenz-v3 will be used.");
    }

    let request = options.make_request_options(env)?;
    let user_dictionary_items = parse_user_dictionary_items(&options)?;
    let learning_type = request.options.learning_type;
    let session_options = AncoSessionOptions {
        input_style: options.input_style(),
        display_top_n: options.display_top_n()?,
        debug_possible_nexts: true,
        user_dictionary_items,
        ..AncoSessionOptions::default()
    };
    let mut session = anco_session_with_dictionary_directory(
        &env.dictionary_directory()?,
        request.options,
        &session_options,
    );

    io.print(&format!(
        "Working with {} mode. Memory path is {}.",
        learning_type_name(learning_type),
        request.memory_url_description
    ));

    let mut replay = match values.string("replay") {
        Some(path) => Some(load_replay_inputs(path)?.into_iter()),
        None => None,
    };
    loop {
        io.print("");
        io.print(&bold(PROMPT));

        let raw_input = match &mut replay {
            // 最後の `:q` の後には来ない
            Some(inputs) => match inputs.next() {
                Some(line) => line,
                None => return Ok(()),
            },
            None => {
                io.flush();
                match read_line(io.stdin) {
                    Some(line) => line,
                    None => return Ok(()),
                }
            }
        };

        let Some(command) = AncoSessionRequest::decoding(&raw_input) else {
            io.print(&format!(
                "{}: Failed to parse command: {raw_input}",
                bold("Error")
            ));
            continue;
        };

        if let AncoSessionRequest::TypoCorrection(typo) = &command {
            session.record_history(command.clone());
            let config = options.make_experimental_typo_correction_config(typo)?;
            let result = session.experimental_request_typo_correction(&config);
            print_typo_correction_result(io, &result);
            continue;
        }
        match session.execute(command) {
            Ok(result) => {
                print_result(io, &result, options.report_score);
                if result.action == Action::Quit {
                    return Ok(());
                }
            }
            Err(error) => io.print(&format!(
                "{}: {}",
                bold("Error"),
                session_error_text(&error)
            )),
        }
    }
}
