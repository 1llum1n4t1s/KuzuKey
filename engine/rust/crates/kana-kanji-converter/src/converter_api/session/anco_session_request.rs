//! `ConverterAPI/Session/AncoSessionRequest.swift`

use swift_utils::characters;
use swift_utils::float_parse::swift_float;
use swift_utils::number_description::float_description;

use super::super::util::{
    drop_first, has_prefix_string, join, parse_isize, same_string, split_characters,
};

/// `AncoSessionRequest.HelpItem`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpItem {
    pub usage: String,
    pub description: String,
}

/// `AncoSessionRequest.SpecialInput`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialInput {
    EndOfText,
}

impl SpecialInput {
    /// `init?(decoding:)`
    #[must_use]
    pub fn decoding(command: &str) -> Option<Self> {
        if same_string(command, "eot") {
            Some(Self::EndOfText)
        } else {
            None
        }
    }

    /// `encodedCommand`
    #[must_use]
    pub const fn encoded_command(self) -> &'static str {
        match self {
            Self::EndOfText => "eot",
        }
    }
}

/// `AncoSessionRequest.TypoCorrection`
#[derive(Clone, Debug, PartialEq)]
pub struct TypoCorrection {
    pub raw_command: String,
    pub n_best: isize,
    pub beam_size: isize,
    pub top_k: isize,
    pub max_steps: Option<isize>,
    pub alpha: f32,
    pub beta: f32,
    pub gamma: f32,
}

/// `AncoSessionRequest`
#[derive(Clone, Debug, PartialEq)]
pub enum AncoSessionRequest {
    Quit,
    DeleteBackward,
    ClearComposition,
    NextPage,
    Save,
    PredictInput {
        count: isize,
        max_entropy: Option<f32>,
        min_length: isize,
    },
    Help,
    TypoCorrection(TypoCorrection),
    MoveCursor(isize),
    EditSegment(isize),
    SetConfig {
        key: String,
        value: String,
    },
    SetContext(String),
    SpecialInput(SpecialInput),
    DumpHistory(Option<String>),
    SelectCandidate(isize),
    Input(String),
}

fn is_command(command: &str, short: &str, long: Option<&str>) -> bool {
    let matches_name =
        |name: &str| same_string(command, name) || has_prefix_string(command, &format!("{name} "));
    matches_name(short) || long.is_some_and(matches_name)
}

impl AncoSessionRequest {
    /// `helpItems`
    #[must_use]
    pub fn help_items() -> Vec<HelpItem> {
        [
            (":q, :quit", "quit session"),
            (":c, :clear", "clear composition"),
            (":d, :del", "delete one character"),
            (":n, :next", "see more candidates"),
            (":s, :save", "save memory"),
            (
                ":ip [n] [max_entropy=F] [min_length=N]",
                "predict next input character(s) (zenz-v3)",
            ),
            (
                ":tc [n] [beam=N] [top_k=N] [max_steps=N] [alpha=F] [beta=F] [gamma=F]",
                "typo correction candidates (LM + channel)",
            ),
            (":m, :move %d", "move cursor by relative offset"),
            (":e, :edit %d", "edit segment boundary by relative offset"),
            (":cfg key=value", "update session config"),
            (
                ":%d",
                "select candidate at that index (like :3 to select 3rd candidate)",
            ),
            (":ctx %s", "set the string as context"),
            (":input %s", "insert special characters to input"),
            ("eot", "end of text (for finalizing composition)"),
            (
                ":dump %s",
                "dump command history to specified file name (default: history.txt)",
            ),
        ]
        .into_iter()
        .map(|(usage, description)| HelpItem {
            usage: usage.to_owned(),
            description: description.to_owned(),
        })
        .collect()
    }

    /// `helpText`
    #[must_use]
    pub fn help_text() -> String {
        let body = Self::help_items()
            .iter()
            .map(|item| format!("{} - {}", item.usage, item.description))
            .collect::<Vec<_>>()
            .join("\n");
        format!("== anco session commands ==\n{body}")
    }

    /// `init?(decoding:)`
    #[must_use]
    pub fn decoding(command: &str) -> Option<Self> {
        let eq = |name: &str| same_string(command, name);
        if eq(":q") || eq(":quit") {
            return Some(Self::Quit);
        }
        if eq(":d") || eq(":del") {
            return Some(Self::DeleteBackward);
        }
        if eq(":c") || eq(":clear") {
            return Some(Self::ClearComposition);
        }
        if eq(":n") || eq(":next") {
            return Some(Self::NextPage);
        }
        if eq(":s") || eq(":save") {
            return Some(Self::Save);
        }
        if eq(":h") || eq(":help") {
            return Some(Self::Help);
        }
        if is_command(command, ":m", Some(":move")) {
            let parts = split_characters(command, " ", true);
            let [_, count] = parts.as_slice() else {
                return None;
            };
            return Some(Self::MoveCursor(parse_isize(count)?));
        }
        if is_command(command, ":e", Some(":edit")) {
            let parts = split_characters(command, " ", true);
            let [_, count] = parts.as_slice() else {
                return None;
            };
            return Some(Self::EditSegment(parse_isize(count)?));
        }
        if is_command(command, ":tc", None) {
            return Some(Self::decode_typo_correction(command));
        }
        if has_prefix_string(command, ":cfg ") {
            let config = drop_first(command, 5);
            let chars = characters(&config);
            let separator = chars.iter().position(|c| c.as_str() == "=")?;
            return Some(Self::SetConfig {
                key: join(chars.get(..separator).unwrap_or_default()),
                value: join(chars.get(separator + 1..).unwrap_or_default()),
            });
        }
        if is_command(command, ":ip", None) {
            let parts = split_characters(command, " ", true);
            let mut requested_count = 1;
            let mut max_entropy: Option<f32> = None;
            let mut min_length = 1;
            for part in parts.iter().skip(1) {
                if let Some(count) = parse_isize(part) {
                    requested_count = count;
                    continue;
                }
                if has_prefix_string(part, "max_entropy=") {
                    let value = drop_first(part, "max_entropy=".len());
                    if let Some(parsed) = swift_float(&value) {
                        max_entropy = Some(parsed);
                    }
                    continue;
                }
                if has_prefix_string(part, "min_length=") {
                    let value = drop_first(part, "min_length=".len());
                    if let Some(parsed) = parse_isize(&value) {
                        min_length = parsed;
                    }
                }
            }
            return Some(Self::PredictInput {
                count: requested_count,
                max_entropy,
                min_length,
            });
        }
        if has_prefix_string(command, ":ctx") {
            return Some(Self::SetContext(drop_first(command, 5)));
        }
        if has_prefix_string(command, ":input") {
            let special_input = drop_first(command, 7);
            return Some(Self::SpecialInput(SpecialInput::decoding(&special_input)?));
        }
        if has_prefix_string(command, ":dump") {
            return Some(Self::DumpHistory(if characters(command).len() > 6 {
                Some(drop_first(command, 6))
            } else {
                None
            }));
        }
        if has_prefix_string(command, ":") {
            let index = parse_isize(&drop_first(command, 1))?;
            return Some(Self::SelectCandidate(index));
        }
        Some(Self::Input(command.to_owned()))
    }

    fn decode_typo_correction(command: &str) -> Self {
        let parts = split_characters(command, " ", true);
        let mut n_best: isize = 5;
        let mut beam_size: isize = 10;
        let mut top_k: isize = 100;
        let mut max_steps: Option<isize> = None;
        let mut alpha: f32 = 2.0;
        let mut beta: f32 = 3.0;
        let mut gamma: f32 = 2.0;

        for part in parts.iter().skip(1) {
            if let Some(parsed) = parse_isize(part) {
                n_best = parsed;
                continue;
            }
            if has_prefix_string(part, "beam=") {
                if let Some(parsed) = parse_isize(&drop_first(part, "beam=".len())) {
                    beam_size = parsed;
                }
                continue;
            }
            if has_prefix_string(part, "top_k=") {
                if let Some(parsed) = parse_isize(&drop_first(part, "top_k=".len())) {
                    top_k = parsed;
                }
                continue;
            }
            if has_prefix_string(part, "max_steps=") {
                if let Some(parsed) = parse_isize(&drop_first(part, "max_steps=".len())) {
                    max_steps = Some(parsed);
                }
                continue;
            }
            if has_prefix_string(part, "alpha=") {
                if let Some(parsed) = swift_float(&drop_first(part, "alpha=".len())) {
                    alpha = parsed;
                }
                continue;
            }
            if has_prefix_string(part, "beta=") {
                if let Some(parsed) = swift_float(&drop_first(part, "beta=".len())) {
                    beta = parsed;
                }
                continue;
            }
            if has_prefix_string(part, "gamma=")
                && let Some(parsed) = swift_float(&drop_first(part, "gamma=".len()))
            {
                gamma = parsed;
            }
        }

        Self::TypoCorrection(TypoCorrection {
            raw_command: command.to_owned(),
            n_best: 1.max(n_best.min(50)),
            beam_size: 1.max(beam_size.min(256)),
            top_k: 1.max(top_k.min(256)),
            max_steps,
            alpha,
            beta,
            gamma,
        })
    }

    /// `encodedCommand`
    #[must_use]
    pub fn encoded_command(&self) -> String {
        match self {
            Self::Quit => ":q".to_owned(),
            Self::DeleteBackward => ":d".to_owned(),
            Self::ClearComposition => ":c".to_owned(),
            Self::NextPage => ":n".to_owned(),
            Self::Save => ":s".to_owned(),
            Self::PredictInput {
                count,
                max_entropy,
                min_length,
            } => {
                let mut parts = vec![":ip".to_owned()];
                if *count != 1 {
                    parts.push(count.to_string());
                }
                if let Some(max_entropy) = max_entropy {
                    parts.push(format!("max_entropy={}", float_description(*max_entropy)));
                }
                if *min_length != 1 {
                    parts.push(format!("min_length={min_length}"));
                }
                parts.join(" ")
            }
            Self::Help => ":h".to_owned(),
            Self::TypoCorrection(command) => command.raw_command.clone(),
            Self::MoveCursor(count) => format!(":m {count}"),
            Self::EditSegment(count) => format!(":e {count}"),
            Self::SetConfig { key, value } => format!(":cfg {key}={value}"),
            Self::SetContext(context) => format!(":ctx {context}"),
            Self::SpecialInput(input) => format!(":input {}", input.encoded_command()),
            Self::DumpHistory(path) => path
                .as_ref()
                .map_or_else(|| ":dump".to_owned(), |path| format!(":dump {path}")),
            Self::SelectCandidate(index) => format!(":{index}"),
            Self::Input(input) => input.clone(),
        }
    }
}
