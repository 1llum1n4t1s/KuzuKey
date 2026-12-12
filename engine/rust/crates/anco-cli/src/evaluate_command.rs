//! `Sources/CliTool/Subcommands/EvaluateCommand.swift`

use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::input_management::{ComposingText, InputStyle};
use kana_kanji_converter_default_dictionary::converter_with_dictionary_directory;
use swift_utils::{StringUtils, nfc};

use crate::argument_parser::ParsedValues;
use crate::foundation::{FileOperation, cocoa_error_description};
use crate::json::{EvaluationInputItem, Json, decode_evaluation_items, encode};
use crate::options::SharedConversionOptions;
use crate::{CliError, Environment, Io};

/// `EvaluateItemOutput`
#[derive(Clone, Debug)]
pub struct EvaluateItemOutput {
    pub text: String,
    pub score: f64,
}

/// `EvaluateItem`
#[derive(Clone, Debug)]
pub struct EvaluateItem {
    pub query: String,
    pub answers: Vec<String>,
    pub outputs: Vec<EvaluateItemOutput>,
    pub left_context: String,
    pub right_context: String,
    pub entropy: f64,
    /// 正解と判定できた最高の順位（-1 は無し）
    pub max_rank: i64,
}

impl EvaluateItem {
    /// `init(query:answers:left_context:right_context:outputs:)`
    #[must_use]
    pub fn new(
        query: String,
        answers: Vec<String>,
        left_context: Option<String>,
        right_context: Option<String>,
        outputs: Vec<EvaluateItemOutput>,
    ) -> Self {
        let count = outputs.len() as f64;
        let mean = outputs.iter().fold(0.0, |sum, o| sum + o.score) / count;
        let sum_of_exp = outputs
            .iter()
            .fold(0.0, |sum, o| sum + (o.score - mean).exp());
        let entropy = -outputs.iter().fold(0.0, |sum, o| {
            let p = (o.score - mean).exp() / sum_of_exp;
            sum + p * p.ln()
        });
        let max_rank = outputs
            .iter()
            .position(|o| answers.iter().any(|a| nfc(a) == nfc(&o.text)))
            .map_or(-1, |p| i64::try_from(p).unwrap_or(i64::MAX));
        Self {
            query,
            answers,
            outputs,
            left_context: left_context.unwrap_or_default(),
            right_context: right_context.unwrap_or_default(),
            entropy,
            max_rank,
        }
    }

    fn to_json(&self) -> Json {
        let text = |s: &str| Json::Str(s.to_owned());
        Json::Object(vec![
            ("query".to_owned(), text(&self.query)),
            (
                "answers".to_owned(),
                Json::Array(self.answers.iter().map(|a| text(a)).collect()),
            ),
            (
                "outputs".to_owned(),
                Json::Array(
                    self.outputs
                        .iter()
                        .map(|o| {
                            Json::Object(vec![
                                ("text".to_owned(), text(&o.text)),
                                ("score".to_owned(), Json::Double(o.score)),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("left_context".to_owned(), text(&self.left_context)),
            ("right_context".to_owned(), text(&self.right_context)),
            ("entropy".to_owned(), Json::Double(self.entropy)),
            ("max_rank".to_owned(), Json::Int(self.max_rank)),
        ])
    }
}

/// `Int(value)`（元は範囲外・非有限で異常終了する）
fn swift_int(value: f64) -> Result<i64, CliError> {
    if !value.is_finite()
        || value >= 9_223_372_036_854_775_807.0
        || value <= -9_223_372_036_854_775_808.0
    {
        return Err(CliError::Failure(
            "Fatal error: Double value cannot be converted to Int".to_owned(),
        ));
    }
    Ok(value as i64)
}

/// 秒（`Date().timeIntervalSince1970`）
fn timestamp() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// `EvaluateResult`
pub struct EvaluateResult {
    pub n_best: i64,
    pub timestamp: f64,
    pub execution_time: f64,
    pub items: Vec<EvaluateItem>,
}

impl EvaluateResult {
    #[must_use]
    pub fn new(n_best: i64, execution_time: f64, items: Vec<EvaluateItem>) -> Self {
        Self {
            n_best,
            timestamp: timestamp(),
            execution_time,
            items,
        }
    }

    /// `stable` のときの丸め
    pub fn make_stable(&mut self, round_entropy: bool) -> Result<(), CliError> {
        self.execution_time = 0.0;
        self.timestamp = 0.0;
        for item in &mut self.items {
            if round_entropy {
                item.entropy = swift_int(item.entropy * 10.0)? as f64 / 10.0;
            }
            for output in &mut item.outputs {
                output.score = swift_int(output.score)? as f64;
            }
        }
        Ok(())
    }

    fn to_json(&self) -> Json {
        // `stat` は丸める前の `max_rank` から作るが、`max_rank` は丸めで変わらない
        let mut ranks: Vec<(i64, i64)> = Vec::new();
        for item in &self.items {
            match ranks.iter_mut().find(|(rank, _)| *rank == item.max_rank) {
                Some((_, count)) => *count += 1,
                None => ranks.push((item.max_rank, 1)),
            }
        }
        Json::Object(vec![
            ("n_best".to_owned(), Json::Int(self.n_best)),
            ("timestamp".to_owned(), Json::Double(self.timestamp)),
            (
                "execution_time".to_owned(),
                Json::Double(self.execution_time),
            ),
            (
                "stat".to_owned(),
                Json::Object(vec![
                    (
                        "query_count".to_owned(),
                        Json::Int(i64::try_from(self.items.len()).unwrap_or(i64::MAX)),
                    ),
                    (
                        "ranks".to_owned(),
                        Json::Object(
                            ranks
                                .iter()
                                .map(|(rank, count)| (rank.to_string(), Json::Int(*count)))
                                .collect(),
                        ),
                    ),
                ]),
            ),
            (
                "items".to_owned(),
                Json::Array(self.items.iter().map(EvaluateItem::to_json).collect()),
            ),
        ])
    }

    /// 符号化して、`--output` のファイルか標準出力へ
    pub fn write(&self, output: Option<&str>, io: &mut Io<'_>) -> Result<(), CliError> {
        let json = encode(&self.to_json()).map_err(|error| {
            CliError::Failure(format!("EncodingError.invalidValue: {}", error.0))
        })?;
        match output {
            Some(path) => {
                kana_kanji_converter::file_system::write_data(Path::new(path), json.as_bytes())
                    .map_err(|error| {
                        CliError::Failure(cocoa_error_description(
                            &error,
                            FileOperation::Write,
                            path,
                            false,
                        ))
                    })
            }
            None => {
                io.print(&json);
                Ok(())
            }
        }
    }
}

/// `parseInputFile()`
pub fn parse_input_file(path: &str) -> Result<Vec<EvaluationInputItem>, CliError> {
    // `URL(fileURLWithPath: "")` は作業フォルダーを指す
    let target = if path.is_empty() { "." } else { path };
    let data = std::fs::read(target).map_err(|error| {
        CliError::Failure(cocoa_error_description(
            &error,
            FileOperation::Read,
            target,
            false,
        ))
    })?;
    decode_evaluation_items(&data).map_err(CliError::Failure)
}

pub fn run(values: &ParsedValues, env: &Environment, io: &mut Io<'_>) -> Result<(), CliError> {
    let options = SharedConversionOptions::from_values(values);
    let stable = values.flag("stable");
    let ignore_left = values.flag("config_zenzai_ignore_left_context");
    let ignore_right = values.flag("config_zenzai_ignore_right_context");
    let input_items = parse_input_file(values.string("input_file").unwrap_or_default())?;
    let mut converter = converter_with_dictionary_directory(&env.dictionary_directory()?, false);
    let mut execution_time = 0.0;
    let mut result_items = Vec::new();
    for item in input_items {
        let start = Instant::now();
        // セットアップ
        let user_dictionary = item
            .user_dictionary
            .iter()
            .flatten()
            .map(|entry| {
                DicdataElement::with_cid(
                    entry.word.clone(),
                    entry.reading.to_katakana(),
                    CIDData::固有名詞.cid(),
                    MIDData::一般.mid(),
                    -10.0,
                    0.0,
                    DicdataElementMetadata::EMPTY,
                )
            })
            .collect();
        converter.import_dynamic_user_dictionary(user_dictionary, Vec::new());
        // 変換
        let mut composing_text = ComposingText::default();
        composing_text.insert_str_at_cursor_position(&item.query, &InputStyle::Direct);
        let request_options = options.make_evaluate_request_options(
            env,
            item.left_context.as_deref(),
            item.right_context.as_deref(),
            ignore_left,
            ignore_right,
        )?;
        let result = converter.request_candidates(&composing_text, &request_options);
        let reading = item.query.to_katakana();
        let outputs = result
            .main_results
            .iter()
            .filter(|candidate| {
                let ruby: String = candidate.data.iter().map(|d| d.ruby.as_str()).collect();
                nfc(&ruby) == nfc(&reading)
            })
            .take(request_options.n_best)
            .map(|candidate| EvaluateItemOutput {
                text: candidate.text.clone(),
                score: f64::from(candidate.value),
            })
            .collect();
        result_items.push(EvaluateItem::new(
            item.query,
            item.answer,
            item.left_context,
            item.right_context,
            outputs,
        ));
        execution_time += start.elapsed().as_secs_f64();
        // Explicitly reset state
        converter.stop_composition();
    }
    let mut result = EvaluateResult::new(options.config_n_best, execution_time, result_items);
    if stable {
        result.make_stable(true)?;
    }
    result.write(values.string("output"), io)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(text: &str, score: f64) -> EvaluateItemOutput {
        EvaluateItemOutput {
            text: text.to_owned(),
            score,
        }
    }

    #[test]
    fn rank_is_the_first_output_in_the_answers() {
        let item = EvaluateItem::new(
            "q".to_owned(),
            vec!["b".to_owned()],
            None,
            None,
            vec![output("a", -1.0), output("b", -2.0)],
        );
        assert_eq!(item.max_rank, 1);
        assert!(item.entropy > 0.0 && item.entropy < 1.0);
    }

    #[test]
    fn no_outputs_have_zero_entropy_and_no_rank() {
        let item = EvaluateItem::new("q".to_owned(), Vec::new(), None, None, Vec::new());
        assert_eq!(item.max_rank, -1);
        assert_eq!(item.entropy, 0.0);
    }
}
