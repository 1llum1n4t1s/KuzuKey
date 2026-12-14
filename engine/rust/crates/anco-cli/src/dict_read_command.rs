//! `Sources/CliTool/Subcommands/DictCommands/ReadCommand.swift`（`anco dict read`）。
//!
//! 辞書の 1 ファイル（LOUDS）の全項目を読み、`--ruby`・`--word` の正規表現（`wholeMatch`）で絞って並べて出す。
//! 正規表現は `fancy-regex`（`research/swift-regex.md`）。Swift の `Regex` と構文が同じではない（ADR-025）。

use std::path::Path;
use std::time::Instant;

use fancy_regex::{Expr, Regex};
use kana_kanji_converter::dictionary_management::data_structure::DictionaryBuilder;
use kana_kanji_converter::dictionary_management::data_structure::Louds;
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::entry::DicdataElement;
use swift_utils::number_description::{double_description, float_description};
use swift_utils::{characters, nfc};

use crate::argument_parser::ParsedValues;
use crate::foundation::bold;
use crate::swift_sort::sort_by;
use crate::{CliError, Environment, Io};

/// POSIX の文字クラス（`[:alpha:]` など）の Unicode 版。Swift の `Regex` は Unicode で解釈し、`fancy-regex` は ASCII。
fn posix_class(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => r"\p{Alphabetic}",
        "digit" => r"\p{Nd}",
        "alnum" => r"\p{Alphabetic}\p{Nd}",
        "upper" => r"\p{Uppercase}",
        "lower" => r"\p{Lowercase}",
        "space" => r"\s",
        "punct" => r"\p{P}",
        "word" => r"\w",
        _ => return None,
    })
}

/// Swift の `Regex` の構文を `fancy-regex` の構文に寄せる（ADR-025）。
///
/// - `\Q...\E` は文字どおりに直す。`\X` は「基底文字 + 結合文字列」に直す（書記素クラスタの近似）。
/// - `[:alpha:]` などの POSIX クラスは Unicode にする。
/// - 後方先読み（`(?<=`・`(?<!`）は Swift が「サポートしない」誤りにするので、同じく誤りにする。
fn translate_pattern(pattern: &str) -> Result<String, CliError> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    let mut class_depth = 0_usize;
    while let Some(&c) = chars.get(index) {
        match c {
            '\\' => match chars.get(index + 1) {
                Some('Q') => {
                    index += 2;
                    while let Some(&literal) = chars.get(index) {
                        if literal == '\\' && chars.get(index + 1) == Some(&'E') {
                            index += 1;
                            break;
                        }
                        out.push_str(&fancy_regex::escape(&literal.to_string()));
                        index += 1;
                    }
                }
                Some('X') if class_depth == 0 => {
                    out.push_str(r"(?:\r\n|\P{M}\p{M}*)");
                    index += 1;
                }
                Some(&next) => {
                    out.push('\\');
                    out.push(next);
                    index += 1;
                }
                None => out.push('\\'),
            },
            '[' if chars.get(index + 1) == Some(&':') && class_depth > 0 => {
                let rest: String = chars.iter().skip(index + 2).collect();
                let name = rest.find(":]").and_then(|end| rest.get(..end));
                if let Some(name) = name
                    && let Some(unicode) = posix_class(name)
                {
                    out.push_str(unicode);
                    index += 2 + name.chars().count() + 1;
                } else {
                    out.push('[');
                    class_depth += 1;
                }
            }
            '[' => {
                class_depth += 1;
                out.push('[');
            }
            ']' if class_depth > 0 => {
                class_depth -= 1;
                out.push(']');
            }
            '(' if class_depth == 0
                && chars.get(index + 1) == Some(&'?')
                && chars.get(index + 2) == Some(&'<')
                && matches!(chars.get(index + 3), Some('=' | '!')) =>
            {
                return Err(CliError::Failure(
                    "lookbehind is not currently supported".to_owned(),
                ));
            }
            other => out.push(other),
        }
        index += 1;
    }
    Ok(out)
}

/// 下限が上限より大きい繰り返しを探す
fn reversed_repeat(expr: &Expr) -> Option<(usize, usize)> {
    match expr {
        Expr::Repeat { lo, hi, .. } if lo > hi => Some((*lo, *hi)),
        _ => expr.children_iter().find_map(reversed_repeat),
    }
}

/// `wholeMatch(of:)` に当たる、全体に一致する正規表現
fn whole_match_regex(pattern: &str) -> Result<Regex, CliError> {
    let pattern = translate_pattern(pattern)?;
    let pattern = pattern.as_str();
    // fancy-regex 0.19 以降は上下限が逆の `{2,1}` を受け付けるので、ここで誤りにする。
    if let Ok(tree) = Expr::parse_tree(pattern)
        && let Some((lo, hi)) = reversed_repeat(&tree.expr)
    {
        return Err(CliError::Failure(format!(
            "range lower bound '{lo}' must be less than or equal to upper bound '{hi}'"
        )));
    }
    // 末尾に改行を足す形は、`(?x)` の後ろの `#` コメントが閉じ括弧を飲むときのため。
    let candidates = [
        format!("\\A(?:{pattern})\\z"),
        format!("\\A(?:{pattern}\n)\\z"),
    ];
    for candidate in &candidates {
        if let Ok(regex) = Regex::new(candidate) {
            return Ok(regex);
        }
    }
    match Regex::new(pattern) {
        Ok(_) => Err(CliError::Failure(format!(
            "unsupported regular expression: {pattern}"
        ))),
        Err(error) => Err(CliError::Failure(error.to_string())),
    }
}

fn is_whole_match(regex: &Regex, text: &str) -> bool {
    regex.is_match(text).unwrap_or(false)
}

/// Swift の `String` の `<`（正規化した Unicode スカラー値の辞書順）
fn string_less(a: &str, b: &str) -> bool {
    nfc(a) < nfc(b)
}

fn character_count(text: &str) -> usize {
    characters(text).len()
}

fn print_time(start: Instant) -> String {
    format!(
        "- time for execute: {}",
        double_description(start.elapsed().as_secs_f64())
    )
}

pub fn run(values: &ParsedValues, _env: &Environment, io: &mut Io<'_>) -> Result<(), CliError> {
    let start = Instant::now();
    let target = values.string("target").unwrap_or("");
    let directory = values.string("dictionary_dir").unwrap_or("./");
    let ruby_filter = values.string("ruby").unwrap_or("");
    let word_filter = values.string("word").unwrap_or("");
    let sort = values.string("sort").unwrap_or("ruby");
    let is_memory = target == "memory";
    let header = bold(&format!("=== Summary for target {target} ==="));

    let identifier = DictionaryBuilder::escaped_identifier(target);
    let Some(louds) = Louds::load(&identifier, Path::new(directory)) else {
        io.print(&format!(
            "{header}\n- directory: {directory}\n- target: {target}\n- memory?: {is_memory}\n- result: LOUDS data was not found\n{}",
            print_time(start)
        ));
        return Ok(());
    };
    // ありったけ取り出す
    let node_indices = louds.prefix_node_indices(&[], i64::MAX, i64::MAX);
    let store = DicdataStore::new(Path::new(directory), false);
    let result = store.get_dicdata_from_loudstxt3(target, &node_indices, &store.prepare_state());
    let mut filtered: Vec<DicdataElement> = result.clone();
    let mut has_filter = false;
    if !ruby_filter.is_empty() {
        let filter = whole_match_regex(ruby_filter)?;
        has_filter = true;
        filtered.retain(|e| is_whole_match(&filter, &e.ruby));
    }
    if !word_filter.is_empty() {
        let filter = whole_match_regex(word_filter)?;
        has_filter = true;
        filtered.retain(|e| is_whole_match(&filter, &e.word));
    }

    io.print(&format!(
        "{header}\n- directory: {directory}\n- target: {target}\n- memory?: {is_memory}\n- count of entry: {}\n{}",
        result.len(),
        print_time(start)
    ));

    if has_filter {
        match sort {
            "value" => sort_by(&mut filtered, |a, b| a.value() < b.value()),
            "word" => sort_by(&mut filtered, |a, b| string_less(&a.word, &b.word)),
            // 狭義弱順序ではない比較（元のまま）
            _ => sort_by(&mut filtered, |a, b| {
                string_less(&a.ruby, &b.ruby) || character_count(&a.ruby) < character_count(&b.ruby)
            }),
        }
        io.print(&bold("=== Found Entries ==="));
        io.print(&format!("- count of found entry: {}", filtered.len()));
        for entry in &filtered {
            io.print(&format!(
                "{} {} {} {} {} {} {} ({}, {}) {} {}",
                bold("Ruby:"),
                entry.ruby,
                bold("Word:"),
                entry.word,
                bold("Value:"),
                float_description(entry.value()),
                bold("CID:"),
                entry.lcid,
                entry.rcid,
                bold("MID:"),
                entry.mid
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, text: &str) -> bool {
        whole_match_regex(pattern).is_ok_and(|r| is_whole_match(&r, text))
    }

    #[test]
    fn matches_the_whole_string_only() {
        assert!(matches("ヰ", "ヰ"));
        assert!(!matches("ヰ", "ヰザ"));
        // 交替は、全体に当たる枝まで戻って試す
        assert!(matches("ヰ|ヰザ", "ヰザ"));
        assert!(matches(".*", ""));
    }

    #[test]
    fn swift_only_syntax_is_translated() {
        assert!(matches(r"\Q.\E", "."));
        assert!(!matches(r"\Q.\E", "a"));
        assert!(matches("[[:alpha:]]+", "ヰ"));
        assert!(matches(r"\X{2}", "ヰザ"));
        assert!(matches("(?x) ヰ # c", "ヰ"));
        assert!(matches("(?=ヰ)ヰ.*", "ヰザ"));
        assert!(matches(r"(ヰ)\1", "ヰヰ"));
    }

    #[test]
    fn lookbehind_is_an_error_like_swift() {
        assert!(matches!(
            whole_match_regex("(?<=ヰ)ザ"),
            Err(CliError::Failure(message)) if message == "lookbehind is not currently supported"
        ));
        assert!(whole_match_regex(r"\(?<=x").is_ok());
        assert!(whole_match_regex("[(?<=x]").is_ok());
        assert!(whole_match_regex("(?<name>ヰ)").is_ok());
    }

    #[test]
    fn invalid_patterns_are_errors() {
        for pattern in ["*a", "[", "ヰ{2,1}", "a)", "("] {
            assert!(whole_match_regex(pattern).is_err(), "{pattern}");
        }
    }

    #[test]
    fn strings_compare_by_normalized_scalars() {
        assert!(string_less("a", "b"));
        // 「が」の分解形と合成形は等しい
        assert!(!string_less("\u{304B}\u{3099}", "\u{304C}"));
        assert!(!string_less("\u{304C}", "\u{304B}\u{3099}"));
    }
}
