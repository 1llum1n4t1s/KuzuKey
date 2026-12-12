//! `Zenz/ZenzPromptBuilder.swift`

use swift_utils::{Character, StringUtils, characters};

use crate::converter_api::convert_request_options::{
    ZenzaiV3DependentMode, ZenzaiVersionDependentMode,
};

const INPUT_TAG: &str = "\u{EE00}";
const OUTPUT_TAG: &str = "\u{EE01}";
const CONTEXT_TAG: &str = "\u{EE02}";
const RIGHT_CONTEXT_TAG: &str = "\u{EE07}";
/// `static let alignmentSeparator`
pub const ALIGNMENT_SEPARATOR: &str = "\u{EE08}";

fn join(chars: &[Character]) -> String {
    chars.iter().map(Character::as_str).collect()
}

/// `String.suffix(n)`（文字数 `n` より短ければ全体。`n` が負なら停止）
#[expect(
    clippy::expect_used,
    reason = "INFALLIBLE: Swift の `suffix(_:)` は負の長さで停止する。同じ条件で停止する"
)]
pub(crate) fn suffix_chars(text: &str, n: isize) -> String {
    let chars = characters(text);
    let n = usize::try_from(n).expect("Can't take a suffix of negative length from a collection");
    let start = chars.len().saturating_sub(n);
    join(chars.get(start..).unwrap_or_default())
}

/// `String.prefix(n)`（文字数 `n` より短ければ全体。`n` が負なら停止）
#[expect(
    clippy::expect_used,
    reason = "INFALLIBLE: Swift の `prefix(_:)` は負の長さで停止する。同じ条件で停止する"
)]
pub(crate) fn prefix_chars(text: &str, n: isize) -> String {
    let chars = characters(text);
    let n = usize::try_from(n).expect("Can't take a prefix of negative length from a collection");
    join(chars.get(..n.min(chars.len())).unwrap_or_default())
}

fn trimmed_context(context: &str, max_length: Option<isize>) -> String {
    if context.is_empty() {
        return String::new();
    }
    suffix_chars(context, max_length.unwrap_or(40))
}

fn trimmed_mode_context(mode_context: Option<&str>, max_length: Option<isize>) -> String {
    match mode_context {
        None => String::new(),
        Some(context) => suffix_chars(context, max_length.unwrap_or(40)),
    }
}

fn trimmed_right_context(mode_context: Option<&str>, max_length: Option<isize>) -> String {
    match mode_context {
        None => String::new(),
        Some(context) => prefix_chars(context, max_length.unwrap_or(40)),
    }
}

fn v3_conditions(mode: &ZenzaiV3DependentMode) -> Vec<String> {
    let mut conditions = Vec::new();
    for (tag, value) in [
        ("\u{EE03}", &mode.profile),
        ("\u{EE04}", &mode.topic),
        ("\u{EE05}", &mode.style),
        ("\u{EE06}", &mode.preference),
    ] {
        if let Some(value) = value
            && !value.is_empty()
        {
            conditions.push(format!("{tag}{}", suffix_chars(value, 25)));
        }
    }
    conditions
}

/// `enum ZenzPromptBuilder`
pub struct ZenzPromptBuilder;

impl ZenzPromptBuilder {
    /// `alignmentSeparator`
    pub const ALIGNMENT_SEPARATOR: &'static str = ALIGNMENT_SEPARATOR;

    /// `inputPredictionPrompt(leftSideContext:composingText:versionDependentConfig:)`
    #[must_use]
    pub fn input_prediction_prompt(
        left_side_context: &str,
        composing_text: &str,
        version_dependent_config: &ZenzaiVersionDependentMode,
    ) -> Option<String> {
        let ZenzaiVersionDependentMode::V3(mode) = version_dependent_config else {
            return None;
        };
        let conditions = v3_conditions(mode);
        let trimmed_left_context =
            trimmed_context(left_side_context, mode.max_left_side_context_length);
        let trimmed_right_context = trimmed_right_context(
            mode.right_side_context.as_deref(),
            mode.max_right_side_context_length,
        );
        let input = composing_text.to_katakana();
        let mut prompt = conditions.join("");
        if !trimmed_left_context.is_empty() {
            prompt += CONTEXT_TAG;
            prompt += &trimmed_left_context;
        }
        if !trimmed_right_context.is_empty() {
            prompt += RIGHT_CONTEXT_TAG;
            prompt += &trimmed_right_context;
        }
        Some(format!("{prompt}{INPUT_TAG}{input}"))
    }

    /// `typoCorrectionPromptPrefix(leftSideContext:)`
    #[must_use]
    pub fn typo_correction_prompt_prefix(left_side_context: &str) -> String {
        if left_side_context.is_empty() {
            INPUT_TAG.to_string()
        } else {
            format!("{CONTEXT_TAG}{left_side_context}{INPUT_TAG}")
        }
    }

    /// `candidateEvaluationPrompt(input:inputCursorPosition:userDictionaryPrompt:versionDependentConfig:)`
    #[must_use]
    pub fn candidate_evaluation_prompt(
        input: &str,
        input_cursor_position: Option<isize>,
        user_dictionary_prompt: &str,
        version_dependent_config: &ZenzaiVersionDependentMode,
    ) -> String {
        let mut conditions: Vec<String> = Vec::new();
        let left_side_context: String;
        let right_side_context: String;
        let enable_alignment_separator: bool;
        match version_dependent_config {
            ZenzaiVersionDependentMode::V2(mode) => {
                // ユーザ辞書の条件はv2のみ。v3には対応するタグがなく、入力前の余分な文字列として扱われる
                if !user_dictionary_prompt.is_empty() {
                    conditions.push(format!("辞書:{user_dictionary_prompt}"));
                }
                if let Some(profile) = &mode.profile
                    && !profile.is_empty()
                {
                    conditions.push(format!("プロフィール:{}", suffix_chars(profile, 25)));
                }
                left_side_context = trimmed_mode_context(
                    mode.left_side_context.as_deref(),
                    mode.max_left_side_context_length,
                );
                right_side_context = String::new();
                enable_alignment_separator = false;
            }
            ZenzaiVersionDependentMode::V3(mode) => {
                conditions.extend(v3_conditions(mode));
                left_side_context = trimmed_mode_context(
                    mode.left_side_context.as_deref(),
                    mode.max_left_side_context_length,
                );
                right_side_context = trimmed_right_context(
                    mode.right_side_context.as_deref(),
                    mode.max_right_side_context_length,
                );
                enable_alignment_separator = mode.enable_alignment_separator;
            }
        }

        match version_dependent_config {
            ZenzaiVersionDependentMode::V2(_) => {
                if !conditions.is_empty() {
                    format!(
                        "{INPUT_TAG}{input}{CONTEXT_TAG}{}・発言:{left_side_context}{OUTPUT_TAG}",
                        conditions.join("・")
                    )
                } else if !left_side_context.is_empty() {
                    format!("{INPUT_TAG}{input}{CONTEXT_TAG}{left_side_context}{OUTPUT_TAG}")
                } else {
                    format!("{INPUT_TAG}{input}{OUTPUT_TAG}")
                }
            }
            ZenzaiVersionDependentMode::V3(_) => {
                let mut prompt = conditions.join("");
                if !left_side_context.is_empty() {
                    prompt += CONTEXT_TAG;
                    prompt += &left_side_context;
                }
                if !right_side_context.is_empty() {
                    prompt += RIGHT_CONTEXT_TAG;
                    prompt += &right_side_context;
                }
                let prompt_input = if enable_alignment_separator {
                    input_with_alignment_separator(input, input_cursor_position)
                } else {
                    input.to_string()
                };
                format!("{prompt}{INPUT_TAG}{prompt_input}{OUTPUT_TAG}")
            }
        }
    }

    /// `shouldInsertAlignmentSeparator(input:cursorPosition:)`
    #[must_use]
    pub fn should_insert_alignment_separator(input: &str, cursor_position: Option<isize>) -> bool {
        let Some(cursor_position) = cursor_position else {
            return false;
        };
        cursor_position >= 0
            && isize::try_from(characters(input).len()).is_ok_and(|count| cursor_position < count)
    }
}

/// `inputWithAlignmentSeparator(_:cursorPosition:)`
fn input_with_alignment_separator(input: &str, cursor_position: Option<isize>) -> String {
    if !ZenzPromptBuilder::should_insert_alignment_separator(input, cursor_position) {
        return input.to_string();
    }
    let Some(cursor_position) = cursor_position else {
        return input.to_string();
    };
    let chars = characters(input);
    let cursor_index = usize::try_from(cursor_position)
        .unwrap_or(0)
        .min(chars.len());
    let (before, after) = chars.split_at(cursor_index);
    format!("{}{ALIGNMENT_SEPARATOR}{}", join(before), join(after))
}
