//! 元の `anco` の `--help` の出力（幅 80。`CliTool.exe` の実出力から生成した）。

pub const ROOT: &str = r#"OVERVIEW: Anco is A(zooKey) Kana-Ka(n)ji (co)nverter

USAGE: anco <subcommand>

OPTIONS:
  -h, --help              Show help information.

SUBCOMMANDS:
  run (default)           Show help for this utility.
  dict                    Show dict information
  evaluate                Evaluate quality of Conversion for input data.
  zenz_evaluate           Evaluate quality of pure zenz's Conversion for input
                          data.
  session                 Start session for incremental input.
  ngram                   Use EfficientNGram Implementation

  See 'anco help <subcommand>' for detailed help.
"#;

pub const RUN: &str = r#"OVERVIEW: Show help for this utility.

USAGE: anco run [<options>] [<input>]

ARGUMENTS:
  <input>                 ひらがなで表記された入力

OPTIONS:
  --config_n_best <config_n_best>
                          The parameter n (n best parameter) for internal
                          viterbi search. (default: 10)
  -n, --top_n <top_n>     Display top n candidates. (default: 1)
  --zenz <zenz>           gguf format model weight for zenz.
  --mix_english_candidate Enable mixing English Candidates.
  --prediction_mode <prediction_mode>
                          Japanese prediction mode: automix/manualmix/disabled.
                          (default: automix)
  --enable_memory         Enable memory.
  --readwrite_memory <readwrite_memory>
                          Enable read/write memory.
  --readonly_memory <readonly_memory>
                          Enable readonly memory.
  --only_whole_conversion Show only whole conversion (完全一致変換).
  --report_score          Show internal score for the candidate.
  --roman2kana            Use roman2kana input.
  --config_user_dictionary <config_user_dictionary>
                          User Dictionary JSON file path
  --config_zenzai_inference_limit <config_zenzai_inference_limit>
                          inference limit for zenzai. (default:
                          9223372036854775807)
  --config_zenzai_rich_n_best
                          enable rich n_best generation for zenzai.
  --config_profile <config_profile>
                          enable profile prompting for zenz-v2 and later.
  --config_topic <config_topic>
                          enable topic prompting for zenz-v3 and later.
  --config_right_context <config_right_context>
                          enable right context prompting for zenz-v3.2 and
                          later.
  --config_alignment_separator
                          enable alignment separator prompting for zenz-v3.
  --zenz_v2               Use zenz_v2 model.
  --zenz_v3               Use zenz_v3 model.
  --experimental_zenzai_predictive_input
                          Enable experimental zenzai predictive input.
  --config_typo_mode <config_typo_mode>
                          Typo correction mode for normal conversion:
                          auto/on/off. (default: auto)
  --config_typo_ngram_prefix <config_typo_ngram_prefix>
                          Prefix for experimental typo n-gram model files.
  --config_typo_ngram_n <config_typo_ngram_n>
                          n for experimental typo n-gram LM. (default: 5)
                          (default: 5)
  --config_typo_ngram_d <config_typo_ngram_d>
                          discount d for experimental typo n-gram LM. (default:
                          0.75) (default: 0.75)
  --config_zenzai_base_lm <config_zenzai_base_lm>
                          Marisa files for Base LM.
  --config_zenzai_personal_lm <config_zenzai_personal_lm>
                          Marisa files for Personal LM.
  --config_zenzai_personalization_alpha <config_zenzai_personalization_alpha>
                          Strength of personalization (0.5 by default)
                          (default: 0.5)
  -h, --help              Show help information.

"#;

pub const SESSION: &str = r#"OVERVIEW: Start session for incremental input.

USAGE: anco session [<options>] [<input>]

ARGUMENTS:
  <input>                 ひらがなで表記された入力

OPTIONS:
  --config_n_best <config_n_best>
                          The parameter n (n best parameter) for internal
                          viterbi search. (default: 10)
  -n, --top_n <top_n>     Display top n candidates. (default: 1)
  --zenz <zenz>           gguf format model weight for zenz.
  --mix_english_candidate Enable mixing English Candidates.
  --prediction_mode <prediction_mode>
                          Japanese prediction mode: automix/manualmix/disabled.
                          (default: automix)
  --enable_memory         Enable memory.
  --readwrite_memory <readwrite_memory>
                          Enable read/write memory.
  --readonly_memory <readonly_memory>
                          Enable readonly memory.
  --only_whole_conversion Show only whole conversion (完全一致変換).
  --report_score          Show internal score for the candidate.
  --roman2kana            Use roman2kana input.
  --config_user_dictionary <config_user_dictionary>
                          User Dictionary JSON file path
  --config_zenzai_inference_limit <config_zenzai_inference_limit>
                          inference limit for zenzai. (default:
                          9223372036854775807)
  --config_zenzai_rich_n_best
                          enable rich n_best generation for zenzai.
  --config_profile <config_profile>
                          enable profile prompting for zenz-v2 and later.
  --config_topic <config_topic>
                          enable topic prompting for zenz-v3 and later.
  --config_right_context <config_right_context>
                          enable right context prompting for zenz-v3.2 and
                          later.
  --config_alignment_separator
                          enable alignment separator prompting for zenz-v3.
  --zenz_v2               Use zenz_v2 model.
  --zenz_v3               Use zenz_v3 model.
  --experimental_zenzai_predictive_input
                          Enable experimental zenzai predictive input.
  --config_typo_mode <config_typo_mode>
                          Typo correction mode for normal conversion:
                          auto/on/off. (default: auto)
  --config_typo_ngram_prefix <config_typo_ngram_prefix>
                          Prefix for experimental typo n-gram model files.
  --config_typo_ngram_n <config_typo_ngram_n>
                          n for experimental typo n-gram LM. (default: 5)
                          (default: 5)
  --config_typo_ngram_d <config_typo_ngram_d>
                          discount d for experimental typo n-gram LM. (default:
                          0.75) (default: 0.75)
  --config_zenzai_base_lm <config_zenzai_base_lm>
                          Marisa files for Base LM.
  --config_zenzai_personal_lm <config_zenzai_personal_lm>
                          Marisa files for Personal LM.
  --config_zenzai_personalization_alpha <config_zenzai_personalization_alpha>
                          Strength of personalization (0.5 by default)
                          (default: 0.5)
  --replay <replay>       history.txt for replay.
  -h, --help              Show help information.

"#;

pub const EVALUATE: &str = r#"OVERVIEW: Evaluate quality of Conversion for input data.

USAGE: anco evaluate [<options>] [<input-file>]

ARGUMENTS:
  <input-file>            query, answer, tagを備えたjsonファイルへのパス

OPTIONS:
  --output <output>       Output file path.
  --config_n_best <config_n_best>
                          The parameter n (n best parameter) for internal
                          viterbi search. (default: 10)
  -n, --top_n <top_n>     Display top n candidates. (default: 1)
  --zenz <zenz>           gguf format model weight for zenz.
  --mix_english_candidate Enable mixing English Candidates.
  --prediction_mode <prediction_mode>
                          Japanese prediction mode: automix/manualmix/disabled.
                          (default: automix)
  --enable_memory         Enable memory.
  --readwrite_memory <readwrite_memory>
                          Enable read/write memory.
  --readonly_memory <readonly_memory>
                          Enable readonly memory.
  --only_whole_conversion Show only whole conversion (完全一致変換).
  --report_score          Show internal score for the candidate.
  --roman2kana            Use roman2kana input.
  --config_user_dictionary <config_user_dictionary>
                          User Dictionary JSON file path
  --config_zenzai_inference_limit <config_zenzai_inference_limit>
                          inference limit for zenzai. (default:
                          9223372036854775807)
  --config_zenzai_rich_n_best
                          enable rich n_best generation for zenzai.
  --config_profile <config_profile>
                          enable profile prompting for zenz-v2 and later.
  --config_topic <config_topic>
                          enable topic prompting for zenz-v3 and later.
  --config_right_context <config_right_context>
                          enable right context prompting for zenz-v3.2 and
                          later.
  --config_alignment_separator
                          enable alignment separator prompting for zenz-v3.
  --zenz_v2               Use zenz_v2 model.
  --zenz_v3               Use zenz_v3 model.
  --experimental_zenzai_predictive_input
                          Enable experimental zenzai predictive input.
  --config_typo_mode <config_typo_mode>
                          Typo correction mode for normal conversion:
                          auto/on/off. (default: auto)
  --config_typo_ngram_prefix <config_typo_ngram_prefix>
                          Prefix for experimental typo n-gram model files.
  --config_typo_ngram_n <config_typo_ngram_n>
                          n for experimental typo n-gram LM. (default: 5)
                          (default: 5)
  --config_typo_ngram_d <config_typo_ngram_d>
                          discount d for experimental typo n-gram LM. (default:
                          0.75) (default: 0.75)
  --config_zenzai_base_lm <config_zenzai_base_lm>
                          Marisa files for Base LM.
  --config_zenzai_personal_lm <config_zenzai_personal_lm>
                          Marisa files for Personal LM.
  --config_zenzai_personalization_alpha <config_zenzai_personalization_alpha>
                          Strength of personalization (0.5 by default)
                          (default: 0.5)
  --stable                Report only stable properties; timestamps and values
                          will not be reported.
  --config_zenzai_ignore_left_context
                          ignore left_context
  --config_zenzai_ignore_right_context
                          ignore right_context
  -h, --help              Show help information.

"#;

pub const ZENZ_EVALUATE: &str = r#"OVERVIEW: Evaluate quality of pure zenz's Conversion for input data.

USAGE: anco zenz_evaluate [<input-file>] [--output <output>] [--stable] [--zenz <zenz>]

ARGUMENTS:
  <input-file>            query, answer, tagを備えたjsonファイルへのパス

OPTIONS:
  --output <output>       Output file path.
  --stable                Report only stable properties; timestamps and values
                          will not be reported.
  --zenz <zenz>           gguf format model weight for zenz.
  -h, --help              Show help information.

"#;

// ここから下は `assets/` のファイルを、元の `CliTool.exe` の実出力から生成して取り込む。

pub const HELP: &str = include_str!("assets/help_help.txt");
pub const DICT: &str = include_str!("assets/help_dict.txt");
pub const DICT_READ: &str = include_str!("assets/help_dict_read.txt");
pub const DICT_BUILD: &str = include_str!("assets/help_dict_build.txt");
pub const NGRAM: &str = include_str!("assets/help_ngram.txt");
pub const NGRAM_TRAIN: &str = include_str!("assets/help_ngram_train.txt");
pub const NGRAM_INFERENCE: &str = include_str!("assets/help_ngram_inference.txt");

/// `--experimental-dump-help` の JSON（コマンドの並びごと）
pub const DUMP_ROOT: &str = include_str!("assets/dump_root.json");
pub const DUMP_HELP: &str = include_str!("assets/dump_help.json");
pub const DUMP_RUN: &str = include_str!("assets/dump_run.json");
pub const DUMP_SESSION: &str = include_str!("assets/dump_session.json");
pub const DUMP_EVALUATE: &str = include_str!("assets/dump_evaluate.json");
pub const DUMP_ZENZ_EVALUATE: &str = include_str!("assets/dump_zenz_evaluate.json");
pub const DUMP_DICT: &str = include_str!("assets/dump_dict.json");
pub const DUMP_DICT_READ: &str = include_str!("assets/dump_dict_read.json");
pub const DUMP_DICT_BUILD: &str = include_str!("assets/dump_dict_build.json");
pub const DUMP_NGRAM: &str = include_str!("assets/dump_ngram.json");
pub const DUMP_NGRAM_TRAIN: &str = include_str!("assets/dump_ngram_train.json");
pub const DUMP_NGRAM_INFERENCE: &str = include_str!("assets/dump_ngram_inference.json");

/// `--generate-completion-script` のスクリプト
pub const COMPLETION_BASH: &str = include_str!("assets/completion_bash.txt");
pub const COMPLETION_ZSH: &str = include_str!("assets/completion_zsh.txt");
pub const COMPLETION_FISH: &str = include_str!("assets/completion_fish.txt");
