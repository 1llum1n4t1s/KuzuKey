//! `Sources/CliTool/Anco.swift` と、`CommandParser` の下り解析（`descendingParse`）。
//!
//! コマンドは木（ルート → `run`・`session`・`evaluate`・`zenz_evaluate`・`dict`（`read`・`build`）・`ngram`
//! （`train`・`inference`）・`help`）で、ルートの `run` が既定のサブコマンド。

use crate::argument_parser::{
    ArgumentDefinition, BuiltInFlag, Name, ParsedValues, ParserError, SplitArguments, ValueType,
    check_for_built_in_flags, check_leftover, error_message, help_message, lenient_parse,
    peek_first_value, pop_first_value, remove_used, usage_with_see, validation_text,
};
use crate::options::{
    dict_build_definitions, dict_read_definitions, evaluate_definitions, help_definitions,
    ngram_inference_definitions, ngram_train_definitions, run_definitions, session_definitions,
    zenz_evaluate_definitions,
};
use crate::{
    CliError, Environment, Io, Outcome, dict_build_command, dict_read_command, evaluate_command,
    help_text, ngram_command, run_command, session_command, zenz_evaluate_command,
};

/// 停止（`fatalError`・範囲外の添字など）した Windows のプロセスの終了コード（`0xC000001D`）
const CRASH_EXIT_CODE: i32 = -1_073_741_795;

/// コマンドの木の節
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Node {
    Root,
    Help,
    Run,
    Session,
    Evaluate,
    ZenzEvaluate,
    Dict,
    DictRead,
    DictBuild,
    NGram,
    NGramTrain,
    NGramInference,
}

impl Node {
    /// ルートの子（宣言の順。`help` は暗黙に足される）
    const ROOT_CHILDREN: [Node; 7] = [
        Node::Run,
        Node::Dict,
        Node::Evaluate,
        Node::ZenzEvaluate,
        Node::Session,
        Node::NGram,
        Node::Help,
    ];

    fn children(self) -> &'static [Node] {
        match self {
            Self::Root => &Self::ROOT_CHILDREN,
            Self::Dict => &[Self::DictRead, Self::DictBuild],
            Self::NGram => &[Self::NGramTrain, Self::NGramInference],
            _ => &[],
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Root => "anco",
            Self::Help => "help",
            Self::Run => "run",
            Self::Session => "session",
            Self::Evaluate => "evaluate",
            Self::ZenzEvaluate => "zenz_evaluate",
            Self::Dict => "dict",
            Self::DictRead => "read",
            Self::DictBuild => "build",
            Self::NGram => "ngram",
            Self::NGramTrain => "train",
            Self::NGramInference => "inference",
        }
    }

    fn child(self, name: &str) -> Option<Self> {
        self.children().iter().copied().find(|c| c.name() == name)
    }

    fn default_subcommand(self) -> Option<Self> {
        (self == Self::Root).then_some(Self::Run)
    }

    fn definitions(self) -> Vec<ArgumentDefinition> {
        match self {
            Self::Root | Self::Dict | Self::NGram => Vec::new(),
            Self::Help => help_definitions(),
            Self::Run => run_definitions(),
            Self::Session => session_definitions(),
            Self::Evaluate => evaluate_definitions(),
            Self::ZenzEvaluate => zenz_evaluate_definitions(),
            Self::DictRead => dict_read_definitions(),
            Self::DictBuild => dict_build_definitions(),
            Self::NGramTrain => ngram_train_definitions(),
            Self::NGramInference => ngram_inference_definitions(),
        }
    }

    fn help(self) -> &'static str {
        match self {
            Self::Root => help_text::ROOT,
            Self::Help => help_text::HELP,
            Self::Run => help_text::RUN,
            Self::Session => help_text::SESSION,
            Self::Evaluate => help_text::EVALUATE,
            Self::ZenzEvaluate => help_text::ZENZ_EVALUATE,
            Self::Dict => help_text::DICT,
            Self::DictRead => help_text::DICT_READ,
            Self::DictBuild => help_text::DICT_BUILD,
            Self::NGram => help_text::NGRAM,
            Self::NGramTrain => help_text::NGRAM_TRAIN,
            Self::NGramInference => help_text::NGRAM_INFERENCE,
        }
    }

    fn dump(self) -> &'static str {
        match self {
            Self::Root => help_text::DUMP_ROOT,
            Self::Help => help_text::DUMP_HELP,
            Self::Run => help_text::DUMP_RUN,
            Self::Session => help_text::DUMP_SESSION,
            Self::Evaluate => help_text::DUMP_EVALUATE,
            Self::ZenzEvaluate => help_text::DUMP_ZENZ_EVALUATE,
            Self::Dict => help_text::DUMP_DICT,
            Self::DictRead => help_text::DUMP_DICT_READ,
            Self::DictBuild => help_text::DUMP_DICT_BUILD,
            Self::NGram => help_text::DUMP_NGRAM,
            Self::NGramTrain => help_text::DUMP_NGRAM_TRAIN,
            Self::NGramInference => help_text::DUMP_NGRAM_INFERENCE,
        }
    }

    /// `Usage:` の本体（`anco ...`）
    fn usage_line(self) -> &'static str {
        match self {
            Self::Root => "anco <subcommand>",
            Self::Help => "anco help [<subcommands> ...]",
            Self::Run => "anco run [<options>] [<input>]",
            Self::Session => "anco session [<options>] [<input>]",
            Self::Evaluate => "anco evaluate [<options>] [<input-file>]",
            Self::ZenzEvaluate => {
                "anco zenz_evaluate [<input-file>] [--output <output>] [--stable] [--zenz <zenz>]"
            }
            Self::Dict => "anco dict <subcommand>",
            Self::DictRead => {
                "anco dict read [<target>] [--dictionary_dir <dictionary_dir>] [--ruby <ruby>] [--word <word>] [--sort <sort>]"
            }
            Self::DictBuild => {
                "anco dict build [--work_dir <work_dir>] [--gitkeep] [--clean] [--verbose]"
            }
            Self::NGram => "anco ngram <subcommand>",
            Self::NGramTrain => {
                "anco ngram train [<target>] [--output_dir <output_dir>] [-n <n>] [--resume <resume>] [--min_count <min_count>]"
            }
            Self::NGramInference => {
                "anco ngram inference [<lm-pattern>] [--another_lm <another_lm>] [--alpha <alpha>] [--prompt <prompt>] [-n <n>] [--length <length>]"
            }
        }
    }

    /// `See 'anco x --help'` の `anco x`
    fn command_names(self) -> &'static str {
        match self {
            Self::Root => "anco",
            Self::Help => "anco help",
            Self::Run => "anco run",
            Self::Session => "anco session",
            Self::Evaluate => "anco evaluate",
            Self::ZenzEvaluate => "anco zenz_evaluate",
            Self::Dict => "anco dict",
            Self::DictRead => "anco dict read",
            Self::DictBuild => "anco dict build",
            Self::NGram => "anco ngram",
            Self::NGramTrain => "anco ngram train",
            Self::NGramInference => "anco ngram inference",
        }
    }

    /// `help` コマンド自身は `helpNames: []` なので、`See '...' for more information.` が付かない。
    fn usage(self) -> String {
        if self == Self::Help {
            format!("Usage: {}", self.usage_line())
        } else {
            usage_with_see(self.usage_line(), self.command_names())
        }
    }
}

/// 解析の誤りを出す（終了コード 160）。
fn parse_error(io: &mut Io<'_>, node: Node, error: &ParserError) -> Outcome {
    let set = node.definitions();
    let text = validation_text(
        &error_message(&set, error),
        &help_message(&set, error),
        &node.usage(),
    );
    io.print_error(&text);
    Outcome::Exit(160)
}

/// 本文を出して正常終了（`print` が 1 つ改行を足す）
fn show_text(io: &mut Io<'_>, text: &str) -> Outcome {
    io.print(text.strip_suffix('\n').unwrap_or(text));
    Outcome::Exit(0)
}

/// `help` コマンドが指す節（`commandStack(for:)`: 見つからない名前で止まる）
fn help_target(subcommands: &[String]) -> Node {
    let mut node = Node::Root;
    for name in subcommands {
        match node.child(name) {
            Some(child) => node = child,
            None => break,
        }
    }
    node
}

/// `--generate-completion-script` の要求（`checkForCompletionScriptRequest`）
fn completion_request(io: &mut Io<'_>, split: &SplitArguments) -> Outcome {
    const SHELLS: &str =
        "Please use --generate-completion-script=<shell> with one of:\n    zsh bash fish";
    let set = vec![ArgumentDefinition::option(
        "generate-completion-script",
        vec![Name::Long("generate-completion-script".to_owned())],
        ValueType::String,
        "",
    )];
    let shell = match lenient_parse(&set, split) {
        Ok((values, _)) => values
            .string("generate-completion-script")
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        Err(_) => None,
    };
    let script = match shell.as_deref() {
        Some("bash") => help_text::COMPLETION_BASH,
        Some("zsh") => help_text::COMPLETION_ZSH,
        Some("fish") => help_text::COMPLETION_FISH,
        Some(other) => {
            io.print_error(&validation_text(
                &format!("Can't generate completion scripts for '{other}'.\n{SHELLS}"),
                "",
                &Node::Root.usage(),
            ));
            return Outcome::Exit(160);
        }
        None => {
            io.print_error(&validation_text(
                &format!("Can't autodetect a supported shell.\n{SHELLS}"),
                "",
                &Node::Root.usage(),
            ));
            return Outcome::Exit(160);
        }
    };
    show_text(io, script)
}

pub fn main(args: &[String], env: &Environment, io: &mut Io<'_>) -> Outcome {
    // シェル補完の内部プロトコル（`---completion`）は、元でも常に内部の誤りになる
    if args.first().is_some_and(|a| a == "---completion") {
        io.print_error(&validation_text(
            "Internal error. Invalid state while parsing command-line arguments.",
            "",
            &Node::Root.usage(),
        ));
        return Outcome::Exit(160);
    }
    let mut split = match SplitArguments::new(args) {
        Ok(split) => split,
        Err(error) => return parse_error(io, Node::Root, &error),
    };
    if split.contains_long("generate-completion-script") {
        return completion_request(io, &split);
    }

    // 下り解析: 子のコマンド名が先頭にあれば降りる。無ければ単独の組み込みフラグ、それから既定のサブコマンド。
    let mut node = Node::Root;
    while !node.children().is_empty() {
        if let Some(name) = peek_first_value(&split)
            && let Some(child) = node.child(&name)
        {
            pop_first_value(&mut split);
            node = child;
            continue;
        }
        match check_for_built_in_flags(&split, true) {
            BuiltInFlag::Help => return show_text(io, node.help()),
            BuiltInFlag::DumpHelp => return show_text(io, node.dump()),
            BuiltInFlag::None => {}
        }
        match node.default_subcommand() {
            Some(default) => node = default,
            None => break,
        }
    }

    let set = node.definitions();
    let (values, used) = match lenient_parse(&set, &split) {
        Ok(parsed) => parsed,
        Err(error) => return parse_error(io, node, &error),
    };
    remove_used(&mut split, &used);
    match check_for_built_in_flags(&split, false) {
        // `help` には help の名前が無いので、`--help-hidden` は未知のオプションとして残る。
        BuiltInFlag::Help if node != Node::Help => return show_text(io, node.help()),
        BuiltInFlag::DumpHelp => return show_text(io, node.dump()),
        BuiltInFlag::Help | BuiltInFlag::None => {}
    }
    if let Err(error) = check_leftover(&split) {
        return parse_error(io, node, &error);
    }
    let result = run_node(node, &values, env, io);
    finish(io, result)
}

/// 葉のコマンドを動かす（`run()`）。`help` と、サブコマンドを持つ節（`dict`・`ngram`）はヘルプを出す。
fn run_node(
    node: Node,
    values: &ParsedValues,
    env: &Environment,
    io: &mut Io<'_>,
) -> Result<(), CliError> {
    match node {
        Node::Root | Node::Dict | Node::NGram => {
            show_text(io, node.help());
            Ok(())
        }
        Node::Help => {
            show_text(io, help_target(&values.strings("subcommands")).help());
            Ok(())
        }
        Node::Run => run_command::run(values, env, io),
        Node::Session => session_command::run(values, env, io),
        Node::Evaluate => evaluate_command::run(values, env, io),
        Node::ZenzEvaluate => zenz_evaluate_command::run(values, env, io),
        Node::DictRead => dict_read_command::run(values, env, io),
        Node::DictBuild => dict_build_command::run(values, env, io),
        Node::NGramTrain => ngram_command::run_train(values, env, io),
        Node::NGramInference => ngram_command::run_inference(values, env, io),
    }
}

/// `exit(withError:)`
fn finish(io: &mut Io<'_>, result: Result<(), CliError>) -> Outcome {
    match result {
        Ok(()) => Outcome::Exit(0),
        Err(CliError::Validation(message)) => {
            io.print_error(&validation_text(&message, "", &Node::Root.usage()));
            Outcome::Exit(160)
        }
        Err(CliError::Failure(message)) => {
            io.print_error(&format!("Error: {message}"));
            Outcome::Exit(1)
        }
        Err(CliError::Crash(message)) => {
            io.print_error(&message);
            Outcome::Crash(CRASH_EXIT_CODE)
        }
    }
}
