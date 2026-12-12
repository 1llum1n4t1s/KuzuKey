//! `Sources/CliTool/Subcommands/SharedConversionOptions.swift` と、各サブコマンドの引数の定義。

use std::path::PathBuf;

use kana_kanji_converter::conversion_algorithms::zenzai::zenz::zenzai_typo_candidate_generator::{
    ExperimentalTypoCorrectionConfig, NGramLanguageModel, TypoCorrectionLanguageModel,
};
use kana_kanji_converter::converter_api::convert_request_options::{
    Metadata, PersonalizationMode, PredictionMode, RequestQuery, TypoCorrectionMode, ZenzaiMode,
    ZenzaiV2DependentMode, ZenzaiV3DependentMode, ZenzaiVersionDependentMode,
};
use kana_kanji_converter::converter_api::session::TypoCorrection;
use kana_kanji_converter::converter_api::{ConvertRequestOptions, KeyboardLanguage};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::InputStyle;
use kana_kanji_converter_default_dictionary::text_replacer_with_emoji_dictionary_file;

use crate::argument_parser::{ArgumentDefinition, Name, ParsedValues, ValueType};
use crate::foundation::{file_url_description, temporary_uuid_directory};
use crate::{CliError, Environment};

fn long(name: &str) -> Name {
    Name::Long(name.to_owned())
}

fn short(name: &str) -> Name {
    Name::Short(name.to_owned())
}

fn option(name: &'static str, value_type: ValueType, help: &'static str) -> ArgumentDefinition {
    ArgumentDefinition::option(name, vec![long(name)], value_type, help)
}

fn flag(name: &'static str, help: &'static str) -> ArgumentDefinition {
    ArgumentDefinition::flag(name, vec![long(name)], help)
}

/// `SharedConversionOptions` の引数（宣言の順）
#[must_use]
pub fn shared_definitions() -> Vec<ArgumentDefinition> {
    use ValueType::{Double, Float, Int, String};
    vec![
        option(
            "config_n_best",
            Int,
            "The parameter n (n best parameter) for internal viterbi search.",
        ),
        ArgumentDefinition::option(
            "top_n",
            vec![short("n"), long("top_n")],
            Int,
            "Display top n candidates.",
        ),
        option("zenz", String, "gguf format model weight for zenz."),
        flag("mix_english_candidate", "Enable mixing English Candidates."),
        option(
            "prediction_mode",
            String,
            "Japanese prediction mode: automix/manualmix/disabled.",
        ),
        flag("enable_memory", "Enable memory."),
        option("readwrite_memory", String, "Enable read/write memory."),
        option("readonly_memory", String, "Enable readonly memory."),
        flag(
            "only_whole_conversion",
            "Show only whole conversion (完全一致変換).",
        ),
        flag("report_score", "Show internal score for the candidate."),
        flag("roman2kana", "Use roman2kana input."),
        option(
            "config_user_dictionary",
            String,
            "User Dictionary JSON file path",
        ),
        option(
            "config_zenzai_inference_limit",
            Int,
            "inference limit for zenzai.",
        ),
        flag(
            "config_zenzai_rich_n_best",
            "enable rich n_best generation for zenzai.",
        ),
        option(
            "config_profile",
            String,
            "enable profile prompting for zenz-v2 and later.",
        ),
        option(
            "config_topic",
            String,
            "enable topic prompting for zenz-v3 and later.",
        ),
        option(
            "config_right_context",
            String,
            "enable right context prompting for zenz-v3.2 and later.",
        ),
        flag(
            "config_alignment_separator",
            "enable alignment separator prompting for zenz-v3.",
        ),
        flag("zenz_v2", "Use zenz_v2 model."),
        flag("zenz_v3", "Use zenz_v3 model."),
        flag(
            "experimental_zenzai_predictive_input",
            "Enable experimental zenzai predictive input.",
        ),
        option(
            "config_typo_mode",
            String,
            "Typo correction mode for normal conversion: auto/on/off.",
        ),
        option(
            "config_typo_ngram_prefix",
            String,
            "Prefix for experimental typo n-gram model files.",
        ),
        option(
            "config_typo_ngram_n",
            Int,
            "n for experimental typo n-gram LM. (default: 5)",
        ),
        option(
            "config_typo_ngram_d",
            Double,
            "discount d for experimental typo n-gram LM. (default: 0.75)",
        ),
        option("config_zenzai_base_lm", String, "Marisa files for Base LM."),
        option(
            "config_zenzai_personal_lm",
            String,
            "Marisa files for Personal LM.",
        ),
        option(
            "config_zenzai_personalization_alpha",
            Float,
            "Strength of personalization (0.5 by default)",
        ),
    ]
}

/// `Run` の引数
#[must_use]
pub fn run_definitions() -> Vec<ArgumentDefinition> {
    let mut set = vec![ArgumentDefinition::positional(
        "input",
        "input",
        "ひらがなで表記された入力",
    )];
    set.extend(shared_definitions());
    set
}

/// `Session` の引数
#[must_use]
pub fn session_definitions() -> Vec<ArgumentDefinition> {
    let mut set = run_definitions();
    set.push(option(
        "replay",
        ValueType::String,
        "history.txt for replay.",
    ));
    set
}

/// `Evaluate` の引数
#[must_use]
pub fn evaluate_definitions() -> Vec<ArgumentDefinition> {
    let mut set = vec![
        ArgumentDefinition::positional(
            "input_file",
            "input-file",
            "query, answer, tagを備えたjsonファイルへのパス",
        ),
        option("output", ValueType::String, "Output file path."),
    ];
    set.extend(shared_definitions());
    set.push(flag(
        "stable",
        "Report only stable properties; timestamps and values will not be reported.",
    ));
    set.push(flag(
        "config_zenzai_ignore_left_context",
        "ignore left_context",
    ));
    set.push(flag(
        "config_zenzai_ignore_right_context",
        "ignore right_context",
    ));
    set
}

/// `ZenzEvaluate` の引数
#[must_use]
pub fn zenz_evaluate_definitions() -> Vec<ArgumentDefinition> {
    vec![
        ArgumentDefinition::positional(
            "input_file",
            "input-file",
            "query, answer, tagを備えたjsonファイルへのパス",
        ),
        option("output", ValueType::String, "Output file path."),
        flag(
            "stable",
            "Report only stable properties; timestamps and values will not be reported.",
        ),
        option(
            "zenz",
            ValueType::String,
            "gguf format model weight for zenz.",
        ),
    ]
}

/// `Dict.Read.SortOrder` の `rawValue`
pub const SORT_ORDERS: &[&str] = &["value", "ruby", "word"];

/// `HelpCommand` の引数
#[must_use]
pub fn help_definitions() -> Vec<ArgumentDefinition> {
    vec![
        ArgumentDefinition::positional_array("subcommands", "subcommands", ""),
        ArgumentDefinition::flag(
            "help",
            vec![
                short("h"),
                long("help"),
                Name::LongWithSingleDash("help".to_owned()),
            ],
            "",
        ),
    ]
}

/// `Dict.Read` の引数
#[must_use]
pub fn dict_read_definitions() -> Vec<ArgumentDefinition> {
    vec![
        ArgumentDefinition::positional("target", "target", "辞書データのfilename"),
        ArgumentDefinition::option(
            "dictionary_dir",
            vec![short("d"), long("dictionary_dir")],
            ValueType::String,
            "The directory for dictionary data.",
        ),
        option("ruby", ValueType::String, "Regex for entry ruby filter"),
        option("word", ValueType::String, "Regex for entry word filter"),
        option("sort", ValueType::OneOf(SORT_ORDERS), "Sort order"),
    ]
}

/// `Dict.Build` の引数
#[must_use]
pub fn dict_build_definitions() -> Vec<ArgumentDefinition> {
    vec![
        option(
            "work_dir",
            ValueType::String,
            "Work directory that contains (1) `c/` which contains csv file named 'cid.csv' for each cid, and mm.csv which is a csv file of mid-mid bigram matrix; (2) `worddict/`, which contains tsv formatted file of the dictionary; (3) mm.csv which is a csv file of mid-mid bigram matrix.",
        ),
        ArgumentDefinition::flag(
            "gitkeep",
            vec![short("k"), long("gitkeep")],
            "Adds .gitkeep file.",
        ),
        ArgumentDefinition::flag(
            "clean",
            vec![short("c"), long("clean")],
            "Cleans target directory.",
        ),
        ArgumentDefinition::flag(
            "verbose",
            vec![short("v"), long("verbose")],
            "Verbose logs.",
        ),
    ]
}

/// `NGram.Train` の引数
#[must_use]
pub fn ngram_train_definitions() -> Vec<ArgumentDefinition> {
    vec![
        ArgumentDefinition::positional("target", "target", "学習テキストデータのfilename"),
        ArgumentDefinition::option(
            "output_dir",
            vec![short("o"), long("output_dir")],
            ValueType::String,
            "The directory for output lm data.",
        ),
        ArgumentDefinition::option("n", vec![short("n")], ValueType::Int, "n-gram's n"),
        option("resume", ValueType::String, "Resume from these lm data"),
        option(
            "min_count",
            ValueType::Int,
            "Minimum count threshold for saving LM entries",
        ),
    ]
}

/// `NGram.Inference` の引数
#[must_use]
pub fn ngram_inference_definitions() -> Vec<ArgumentDefinition> {
    vec![
        ArgumentDefinition::positional("lm_pattern", "lm-pattern", "学習済みのLM"),
        option(
            "another_lm",
            ValueType::String,
            "Another lm for flavored decoding",
        ),
        option("alpha", ValueType::Double, "alpha for flavored decoding"),
        ArgumentDefinition::option(
            "prompt",
            vec![short("p"), long("prompt")],
            ValueType::String,
            "The prompt for inference.",
        ),
        ArgumentDefinition::option("n", vec![short("n")], ValueType::Int, "n-gram's n"),
        ArgumentDefinition::option(
            "length",
            vec![short("l"), long("length")],
            ValueType::Int,
            "token length for generation",
        ),
    ]
}

/// `SharedConversionOptions`
#[derive(Clone, Debug)]
pub struct SharedConversionOptions {
    pub config_n_best: i64,
    pub display_top_n: i64,
    pub zenz_weight_path: String,
    pub mix_english_candidate: bool,
    pub prediction_mode: String,
    pub enable_learning: bool,
    pub writable_memory_path: Option<String>,
    pub read_only_memory_path: Option<String>,
    pub only_whole_conversion: bool,
    pub report_score: bool,
    pub roman2kana: bool,
    pub config_user_dictionary: Option<String>,
    pub config_zenzai_inference_limit: i64,
    pub config_request_rich_candidates: bool,
    pub config_zenzai_profile: Option<String>,
    pub config_zenzai_topic: Option<String>,
    pub config_zenzai_right_context: Option<String>,
    pub config_zenzai_alignment_separator: bool,
    pub zenz_v2: bool,
    pub zenz_v3: bool,
    pub experimental_zenzai_predictive_input: bool,
    pub config_typo_mode: String,
    pub config_typo_ngram_prefix: Option<String>,
    pub config_typo_ngram_n: i64,
    pub config_typo_ngram_d: f64,
    pub config_zenzai_base_lm: Option<String>,
    pub config_zenzai_personal_lm: Option<String>,
    pub config_zenzai_personalization_alpha: f32,
}

/// `makeRequestOptions()` の結果と、`Memory path is ...` に出す URL の文字列
pub struct RequestOptionsBuild {
    pub options: ConvertRequestOptions,
    pub memory_url_description: String,
}

fn owned(values: &ParsedValues, key: &str) -> Option<String> {
    values.string(key).map(str::to_owned)
}

fn validation(message: &str) -> CliError {
    CliError::Validation(message.to_owned())
}

fn crash(message: &str) -> CliError {
    CliError::Failure(message.to_owned())
}

impl SharedConversionOptions {
    /// 解析した値から（無いものは既定値）
    #[must_use]
    pub fn from_values(values: &ParsedValues) -> Self {
        Self {
            config_n_best: values.int("config_n_best").unwrap_or(10),
            display_top_n: values.int("top_n").unwrap_or(1),
            zenz_weight_path: owned(values, "zenz").unwrap_or_default(),
            mix_english_candidate: values.flag("mix_english_candidate"),
            prediction_mode: owned(values, "prediction_mode")
                .unwrap_or_else(|| "automix".to_owned()),
            enable_learning: values.flag("enable_memory"),
            writable_memory_path: owned(values, "readwrite_memory"),
            read_only_memory_path: owned(values, "readonly_memory"),
            only_whole_conversion: values.flag("only_whole_conversion"),
            report_score: values.flag("report_score"),
            roman2kana: values.flag("roman2kana"),
            config_user_dictionary: owned(values, "config_user_dictionary"),
            config_zenzai_inference_limit: values
                .int("config_zenzai_inference_limit")
                .unwrap_or(i64::MAX),
            config_request_rich_candidates: values.flag("config_zenzai_rich_n_best"),
            config_zenzai_profile: owned(values, "config_profile"),
            config_zenzai_topic: owned(values, "config_topic"),
            config_zenzai_right_context: owned(values, "config_right_context"),
            config_zenzai_alignment_separator: values.flag("config_alignment_separator"),
            zenz_v2: values.flag("zenz_v2"),
            zenz_v3: values.flag("zenz_v3"),
            experimental_zenzai_predictive_input: values
                .flag("experimental_zenzai_predictive_input"),
            config_typo_mode: owned(values, "config_typo_mode")
                .unwrap_or_else(|| "auto".to_owned()),
            config_typo_ngram_prefix: owned(values, "config_typo_ngram_prefix"),
            config_typo_ngram_n: values.int("config_typo_ngram_n").unwrap_or(5),
            config_typo_ngram_d: values.double("config_typo_ngram_d").unwrap_or(0.75),
            config_zenzai_base_lm: owned(values, "config_zenzai_base_lm"),
            config_zenzai_personal_lm: owned(values, "config_zenzai_personal_lm"),
            config_zenzai_personalization_alpha: values
                .float("config_zenzai_personalization_alpha")
                .unwrap_or(0.5),
        }
    }

    /// `inputStyle`
    #[must_use]
    pub fn input_style(&self) -> InputStyle {
        if self.roman2kana {
            InputStyle::Roman2Kana
        } else {
            InputStyle::Direct
        }
    }

    /// `displayTopN`（`Int`）
    ///
    /// # Errors
    /// `isize` に収まらないとき。
    pub fn display_top_n(&self) -> Result<isize, CliError> {
        isize::try_from(self.display_top_n).map_err(|_| crash("--top_n is out of range"))
    }

    /// `N_best`（`Int` だが、負の値は元が異常終了する）
    fn n_best(&self, value: i64) -> Result<usize, CliError> {
        usize::try_from(value).map_err(|_| {
            crash("Fatal error: --config_n_best must not be negative (the original crashes here)")
        })
    }

    /// `makePersonalizationMode()`
    fn personalization_mode(&self) -> Result<Option<PersonalizationMode>, CliError> {
        if let (Some(base), Some(personal)) =
            (&self.config_zenzai_base_lm, &self.config_zenzai_personal_lm)
        {
            return Ok(Some(PersonalizationMode::new(
                base.clone(),
                personal.clone(),
                5,
                0.75,
                self.config_zenzai_personalization_alpha,
            )));
        }
        if self.config_zenzai_base_lm.is_some() || self.config_zenzai_personal_lm.is_some() {
            return Err(validation(
                "Both --config_zenzai_base_lm and --config_zenzai_personal_lm must be set",
            ));
        }
        Ok(None)
    }

    /// `makeDefaultVersionDependentMode()`
    fn default_version_dependent_mode(&self) -> ZenzaiVersionDependentMode {
        if self.zenz_v2 {
            return ZenzaiVersionDependentMode::V2(ZenzaiV2DependentMode {
                profile: self.config_zenzai_profile.clone(),
                ..ZenzaiV2DependentMode::default()
            });
        }
        ZenzaiVersionDependentMode::V3(ZenzaiV3DependentMode {
            profile: self.config_zenzai_profile.clone(),
            topic: self.config_zenzai_topic.clone(),
            right_side_context: self.config_zenzai_right_context.clone(),
            enable_alignment_separator: self.config_zenzai_alignment_separator,
            ..ZenzaiV3DependentMode::default()
        })
    }

    /// `makeZenzaiMode(versionDependentMode:)`
    fn zenzai_mode(
        &self,
        version_dependent_mode: ZenzaiVersionDependentMode,
    ) -> Result<ZenzaiMode, CliError> {
        if self.zenz_weight_path.is_empty() {
            return Ok(ZenzaiMode::off());
        }
        Ok(ZenzaiMode::on(
            PathBuf::from(&self.zenz_weight_path),
            isize::try_from(self.config_zenzai_inference_limit).unwrap_or(isize::MAX),
            self.config_request_rich_candidates,
            self.personalization_mode()?,
            version_dependent_mode,
        ))
    }

    /// `makeTypoMode()`
    fn typo_mode(&self) -> Result<TypoCorrectionMode, CliError> {
        match self.config_typo_mode.as_str() {
            "auto" => Ok(TypoCorrectionMode::Automatic),
            "on" => Ok(TypoCorrectionMode::Enabled),
            "off" => Ok(TypoCorrectionMode::Disabled),
            other => Err(CliError::Validation(format!(
                "Unknown --config_typo_mode '{other}'. Use auto/on/off."
            ))),
        }
    }

    /// `makePredictionMode()`
    fn prediction_mode(&self) -> Result<PredictionMode, CliError> {
        if self.only_whole_conversion {
            return Ok(PredictionMode::Disabled);
        }
        match swift_utils::character::swift_lowercased(&self.prediction_mode).as_str() {
            "automix" => Ok(PredictionMode::AutoMix),
            "manualmix" => Ok(PredictionMode::ManualMix),
            "disabled" => Ok(PredictionMode::Disabled),
            _ => Err(CliError::Validation(format!(
                "Unknown --prediction_mode '{}'. Use automix/manualmix/disabled.",
                self.prediction_mode
            ))),
        }
    }

    /// `makeRequestOptions()`
    ///
    /// # Errors
    /// 引数の組み合わせが正しくないとき、学習用フォルダーを作れないとき。
    pub fn make_request_options(&self, env: &Environment) -> Result<RequestOptionsBuild, CliError> {
        if (self.zenz_v2 || self.zenz_v3) && self.zenz_weight_path.is_empty() {
            return Err(validation(
                "zenz version is specified but --zenz weight is not specified",
            ));
        }
        let learning_type = if self.writable_memory_path.is_some() {
            LearningType::InputAndOutput
        } else if self.read_only_memory_path.is_some() {
            LearningType::OnlyOutput
        } else if self.enable_learning {
            LearningType::InputAndOutput
        } else {
            LearningType::Nothing
        };

        let japanese_prediction_mode = self.prediction_mode()?;
        let typo_mode = self.typo_mode()?;

        let n_best_value = if self.only_whole_conversion {
            self.config_n_best.max(self.display_top_n)
        } else {
            self.config_n_best
        };
        let n_best = self.n_best(n_best_value)?;

        let explicit_memory = self
            .writable_memory_path
            .as_ref()
            .or(self.read_only_memory_path.as_ref());
        let (memory_directory, memory_url_description) = match explicit_memory {
            Some(path) => (PathBuf::from(path), file_url_description(path)),
            None if learning_type == LearningType::Nothing => {
                (PathBuf::new(), file_url_description(""))
            }
            None => {
                let directory = temporary_uuid_directory();
                let description = format!(
                    "file:///{}",
                    crate::foundation::percent_encode_path(
                        directory.to_string_lossy().trim_start_matches('/')
                    )
                );
                (directory, description)
            }
        };

        let zenzai_mode = self.zenzai_mode(self.default_version_dependent_mode())?;
        let mut options = ConvertRequestOptions::new(
            n_best,
            japanese_prediction_mode,
            PredictionMode::Disabled,
            KeyboardLanguage::JaJP,
            self.mix_english_candidate,
            false,
            false,
            learning_type,
            65536,
            false,
            memory_directory,
            PathBuf::new(),
            text_replacer_with_emoji_dictionary_file(env.bundle.emoji_dictionary_file()),
            None,
            zenzai_mode,
            false,
            self.experimental_zenzai_predictive_input,
            typo_mode,
            Some(Metadata::new("anco for debugging")),
        );
        if self.only_whole_conversion {
            options.request_query = RequestQuery::PerfectMatch;
        }
        if learning_type != LearningType::Nothing
            && self.writable_memory_path.is_none()
            && self.read_only_memory_path.is_none()
            && self.enable_learning
        {
            std::fs::create_dir_all(&options.memory_directory_url).map_err(|error| {
                CliError::Failure(crate::foundation::cocoa_error_description(
                    &error,
                    crate::foundation::FileOperation::Write,
                    &options.memory_directory_url.to_string_lossy(),
                    false,
                ))
            })?;
        }
        Ok(RequestOptionsBuild {
            options,
            memory_url_description,
        })
    }

    /// `makeEvaluateRequestOptions(...)`
    ///
    /// # Errors
    /// 引数の組み合わせが正しくないとき。
    pub fn make_evaluate_request_options(
        &self,
        env: &Environment,
        left_side_context: Option<&str>,
        right_side_context: Option<&str>,
        ignore_left_context: bool,
        ignore_right_context: bool,
    ) -> Result<ConvertRequestOptions, CliError> {
        let n_best = self.n_best(self.config_n_best)?;
        let version_dependent_mode = ZenzaiVersionDependentMode::V3(ZenzaiV3DependentMode {
            left_side_context: if ignore_left_context {
                None
            } else {
                left_side_context.map(str::to_owned)
            },
            right_side_context: if ignore_right_context {
                None
            } else {
                right_side_context.map(str::to_owned)
            },
            enable_alignment_separator: self.config_zenzai_alignment_separator,
            ..ZenzaiV3DependentMode::default()
        });
        let zenzai_mode = self.zenzai_mode(version_dependent_mode)?;
        let typo_mode = self.typo_mode()?;
        let mut options = ConvertRequestOptions::new(
            n_best,
            PredictionMode::Disabled,
            PredictionMode::Disabled,
            KeyboardLanguage::JaJP,
            false,
            false,
            false,
            LearningType::Nothing,
            0,
            false,
            PathBuf::new(),
            PathBuf::new(),
            text_replacer_with_emoji_dictionary_file(env.bundle.emoji_dictionary_file()),
            None,
            zenzai_mode,
            false,
            self.experimental_zenzai_predictive_input,
            typo_mode,
            Some(Metadata::new("anco for debugging")),
        );
        options.request_query = RequestQuery::PerfectMatch;
        Ok(options)
    }

    /// `makeExperimentalTypoCorrectionConfig(from:)`
    ///
    /// # Errors
    /// `--config_typo_ngram_n` が 1 未満のとき（元は `precondition` で異常終了する）。
    pub fn make_experimental_typo_correction_config(
        &self,
        command: &TypoCorrection,
    ) -> Result<ExperimentalTypoCorrectionConfig, CliError> {
        if self.config_typo_ngram_n <= 0 {
            return Err(crash(
                "Fatal error: --config_typo_ngram_n must be positive (the original stops with a precondition failure here)",
            ));
        }
        let language_model = match &self.config_typo_ngram_prefix {
            Some(prefix) if !prefix.is_empty() => {
                TypoCorrectionLanguageModel::Ngram(NGramLanguageModel {
                    prefix: prefix.clone(),
                    n: isize::try_from(self.config_typo_ngram_n).unwrap_or(isize::MAX),
                    d: self.config_typo_ngram_d,
                })
            }
            _ => TypoCorrectionLanguageModel::Zenz,
        };
        Ok(ExperimentalTypoCorrectionConfig::new(
            language_model,
            command.beam_size,
            command.top_k,
            command.n_best,
            command.max_steps,
            command.alpha,
            command.beta,
            command.gamma,
        ))
    }
}
