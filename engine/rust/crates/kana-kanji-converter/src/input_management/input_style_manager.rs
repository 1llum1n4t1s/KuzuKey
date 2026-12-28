//! `InputManagement/InputStyleManager.swift`

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use swift_utils::{Character, characters, nfc};

use super::input_piece::{InputPiece, Modifier};
use super::input_table::{InputTable, InputTableMap, KeyElement, ValueElement};
use super::input_table_id::InputTableID;

/// `InputStyleManager`（シングルトン）
pub struct InputStyleManager {
    tables: RwLock<HashMap<InputTableID, Arc<InputTable>>>,
}

/// `InputStyleManager.ExportError`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportError {
    UnsupportedKeyElement(KeyElement),
}

/// `loadTable(from:)` が投げるエラー（ファイルを読めない、UTF-8 として読めない）。
#[derive(Debug)]
pub enum LoadTableError {
    Io(std::io::Error),
    InvalidUtf8(std::string::FromUtf8Error),
}

impl std::fmt::Display for LoadTableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read input table: {e}"),
            Self::InvalidUtf8(e) => write!(f, "input table is not valid UTF-8: {e}"),
        }
    }
}

impl std::error::Error for LoadTableError {}

/// `InputStyleManager.FormatReport`
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FormatReport {
    FullyValid,
    InvalidLines(Vec<FormatError>),
}

/// `InputStyleManager.FormatError`
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FormatError {
    /// 0-indexed line number
    pub line: usize,
    /// found error
    pub error: FormatErrorCase,
}

/// `InputStyleManager.FormatErrorCase.Side`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Key,
    Value,
}

/// `InputStyleManager.FormatErrorCase`
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FormatErrorCase {
    InvalidTabCount { found: usize },
    UnknownBraceToken { token: String, side: Side },
    UnclosedBrace,
    ShiftTokenNotAtTail { token: String },
    DuplicateRule { first_defined_at: usize },
}

fn ch(c: char) -> Character {
    Character::from_char(c)
}

fn join(chars: &[Character]) -> String {
    chars.iter().map(Character::as_str).collect()
}

/// `String ==`（正規等価）
fn str_eq(a: &str, b: &str) -> bool {
    nfc(a) == nfc(b)
}

/// `CharacterSet.newlines`: U+000A..U+000D、U+0085、U+2028、U+2029
fn is_newline(c: char) -> bool {
    matches!(u32::from(c), 0x0A..=0x0D | 0x85 | 0x2028 | 0x2029)
}

/// `CharacterSet.whitespaces`: 一般カテゴリ Zs とタブ
fn is_whitespace_set(c: char) -> bool {
    matches!(
        u32::from(c),
        0x09 | 0x20 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x202F | 0x205F | 0x3000
    )
}

/// `content.components(separatedBy: .newlines)`: 区切り文字 1 つごとに分ける（連続すると空の要素ができる）。
pub(crate) fn components_by_newlines(content: &str) -> Vec<&str> {
    content.split(is_newline).collect()
}

/// `Substring.split(separator:maxSplits:omittingEmptySubsequences:)`（`Character` 単位）
fn split_chars<'a>(
    chars: &'a [Character],
    separator: &Character,
    max_splits: Option<usize>,
    omit_empty: bool,
) -> Vec<&'a [Character]> {
    let mut result: Vec<&[Character]> = Vec::new();
    let mut start = 0;
    let mut splits = 0;
    let mut i = 0;
    while i < chars.len() {
        if max_splits.is_some_and(|m| splits >= m) {
            break;
        }
        if chars.get(i) == Some(separator) {
            let piece = chars.get(start..i).unwrap_or_default();
            if !(omit_empty && piece.is_empty()) {
                result.push(piece);
                splits += 1;
            }
            start = i + 1;
        }
        i += 1;
    }
    let rest = chars.get(start..).unwrap_or_default();
    if !(omit_empty && rest.is_empty()) {
        result.push(rest);
    }
    result
}

fn contains_sequence(haystack: &[Character], needle: &[Character]) -> bool {
    if needle.is_empty() {
        return true;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

impl InputStyleManager {
    /// `InputStyleManager.shared`
    #[must_use]
    pub fn shared() -> &'static Self {
        static SHARED: OnceLock<InputStyleManager> = OnceLock::new();
        SHARED.get_or_init(|| {
            let tables = HashMap::from([
                (InputTableID::Empty, InputTable::empty()),
                (
                    InputTableID::DefaultRomanToKana,
                    InputTable::default_roman_to_kana(),
                ),
                (InputTableID::DefaultAZIK, InputTable::default_azik()),
                (InputTableID::DefaultKanaJIS, InputTable::default_kana_jis()),
                (InputTableID::DefaultKanaUS, InputTable::default_kana_us()),
            ]);
            Self {
                tables: RwLock::new(tables),
            }
        })
    }

    /// `table(for:)`。未登録の `.tableName` は警告を出して `empty` を返す。
    #[must_use]
    #[expect(
        clippy::expect_used,
        reason = "INFALLIBLE: 組み込みの 5 つの ID は初期化で必ず登録される（Swift の `self.tables[id]!`）"
    )]
    pub fn table(&self, id: &InputTableID) -> Arc<InputTable> {
        let tables = self.tables.read().unwrap_or_else(PoisonError::into_inner);
        match id {
            InputTableID::DefaultRomanToKana
            | InputTableID::DefaultAZIK
            | InputTableID::DefaultKanaUS
            | InputTableID::DefaultKanaJIS
            | InputTableID::Empty => Arc::clone(
                tables
                    .get(id)
                    .expect("built-in input tables are registered at initialization"),
            ),
            InputTableID::TableName(name) => {
                if let Some(table) = tables.get(id) {
                    Arc::clone(table)
                } else {
                    swift_utils::stdout::print_line(&format!(
                        "Warning: Input table {name} not found. Register the table with `InputStyleManager.registerInputStyle` first."
                    ));
                    InputTable::empty()
                }
            }
        }
    }

    fn parse_key(s: &[Character]) -> Vec<KeyElement> {
        let mut result = Vec::new();
        let mut i = 0;
        while let Some(c) = s.get(i) {
            if *c == ch('{')
                && let Some(offset) = s.iter().skip(i).position(|x| *x == ch('}'))
            {
                let end = i + offset;
                let token = join(s.get(i + 1..end).unwrap_or_default());
                let parsed = if str_eq(&token, "composition-separator") {
                    Some(KeyElement::Piece(InputPiece::CompositionSeparator))
                } else if str_eq(&token, "any character") {
                    Some(KeyElement::Any1)
                } else if str_eq(&token, "lbracket") {
                    Some(KeyElement::Piece(InputPiece::Character(ch('{'))))
                } else if str_eq(&token, "rbracket") {
                    Some(KeyElement::Piece(InputPiece::Character(ch('}'))))
                } else if str_eq(&token, "shift 0") {
                    Some(KeyElement::Piece(InputPiece::Key {
                        intention: Some(ch('0')),
                        input: ch('0'),
                        modifiers: BTreeSet::from([Modifier::Shift]),
                    }))
                } else if str_eq(&token, "shift _") {
                    Some(KeyElement::Piece(InputPiece::Key {
                        intention: Some(ch('_')),
                        input: ch('_'),
                        modifiers: BTreeSet::from([Modifier::Shift]),
                    }))
                } else {
                    None
                };
                if let Some(element) = parsed {
                    result.push(element);
                    i = end + 1;
                    continue;
                }
            }
            result.push(KeyElement::Piece(InputPiece::Character(c.clone())));
            i += 1;
        }
        result
    }

    fn parse_value(s: &[Character]) -> Vec<ValueElement> {
        let mut result = Vec::new();
        let mut i = 0;
        while let Some(c) = s.get(i) {
            if *c == ch('{')
                && let Some(offset) = s.iter().skip(i).position(|x| *x == ch('}'))
            {
                let end = i + offset;
                let token = join(s.get(i + 1..end).unwrap_or_default());
                let parsed = if str_eq(&token, "any character") {
                    Some(ValueElement::Any1)
                } else if str_eq(&token, "lbracket") {
                    Some(ValueElement::Character(ch('{')))
                } else if str_eq(&token, "rbracket") {
                    Some(ValueElement::Character(ch('}')))
                } else {
                    None
                };
                if let Some(element) = parsed {
                    result.push(element);
                    i = end + 1;
                    continue;
                }
            }
            result.push(ValueElement::Character(c.clone()));
            i += 1;
        }
        result
    }

    /// `loadTable(from:)`
    ///
    /// # Errors
    /// ファイルを読めないとき、または UTF-8 として読めないとき。
    pub fn load_table(path: &Path) -> Result<InputTable, LoadTableError> {
        let bytes = std::fs::read(path).map_err(LoadTableError::Io)?;
        let content = String::from_utf8(bytes).map_err(LoadTableError::InvalidUtf8)?;
        // 先頭の BOM は 1 個だけ読み飛ばす（`String(contentsOf:encoding: .utf8)` の実測どおり）。
        let content = crate::file_system::strip_leading_bom(content);
        let content = content.as_str();
        let tab = ch('\t');
        let mut map = InputTableMap::default();
        for line in components_by_newlines(content) {
            // 空行は無視
            if line.chars().all(is_whitespace_set) {
                continue;
            }
            let line_chars = characters(line);
            let cols = split_chars(&line_chars, &tab, None, true);
            // 要素の無い行は無視
            let (Some(key), Some(value)) = (cols.first(), cols.get(1)) else {
                continue;
            };
            map.insert(Self::parse_key(key), Self::parse_value(value));
        }
        Ok(InputTable::new(map))
    }

    /// `exportTable(_:)`
    ///
    /// # Errors
    /// `{shift 0}`・`{shift _}` 以外の key の要素があるとき。
    pub fn export_table(table: &InputTable) -> Result<String, ExportError> {
        fn encode_character(c: &Character) -> String {
            if *c == ch('{') {
                "{lbracket}".to_owned()
            } else if *c == ch('}') {
                "{rbracket}".to_owned()
            } else {
                c.as_str().to_owned()
            }
        }

        fn encode_key_element(element: &KeyElement) -> Result<String, ExportError> {
            match element {
                KeyElement::Piece(InputPiece::Character(c)) => Ok(encode_character(c)),
                KeyElement::Piece(InputPiece::CompositionSeparator) => {
                    Ok("{composition-separator}".to_owned())
                }
                KeyElement::Piece(InputPiece::Key {
                    intention,
                    input,
                    modifiers,
                }) => {
                    let shift_only = *modifiers == BTreeSet::from([Modifier::Shift]);
                    if shift_only && intention.as_ref() == Some(&ch('0')) && *input == ch('0') {
                        Ok("{shift 0}".to_owned())
                    } else if shift_only
                        && intention.as_ref() == Some(&ch('_'))
                        && *input == ch('_')
                    {
                        Ok("{shift _}".to_owned())
                    } else {
                        Err(ExportError::UnsupportedKeyElement(element.clone()))
                    }
                }
                KeyElement::Any1 => Ok("{any character}".to_owned()),
            }
        }

        fn encode_value_element(element: &ValueElement) -> String {
            match element {
                ValueElement::Character(c) => encode_character(c),
                ValueElement::Any1 => "{any character}".to_owned(),
            }
        }

        let mut lines: Vec<String> = Vec::new();
        for (key, value) in table.base_mapping().entries() {
            let mut encoded_keys = String::new();
            for element in key {
                encoded_keys.push_str(&encode_key_element(element)?);
            }
            let encoded_values: String = value.iter().map(encode_value_element).collect();
            lines.push(format!("{encoded_keys}\t{encoded_values}"));
        }
        Ok(lines.join("\n"))
    }

    /// `registerInputStyle(table:for:)`
    pub fn register_input_style(table: InputTable, name: &str) {
        let shared = Self::shared();
        shared
            .tables
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(InputTableID::TableName(name.to_owned()), Arc::new(table));
    }

    /// カスタム入力表の内容を検証し、利用者向けに問題を報告する。
    #[must_use]
    pub fn check_format(content: &str) -> FormatReport {
        const KNOWN_KEY_TOKENS: [&str; 6] = [
            "composition-separator",
            "any character",
            "lbracket",
            "rbracket",
            "shift 0",
            "shift _",
        ];
        const KNOWN_VALUE_TOKENS: [&str; 3] = ["any character", "lbracket", "rbracket"];

        /// 戻り値は (allShiftAtTail, encounteredShift)
        fn scan_braces(
            s: &[Character],
            side: Side,
            line_index: usize,
            errors: &mut Vec<FormatError>,
        ) -> (bool, bool) {
            let mut i = 0;
            let mut all_shift_at_tail = true;
            let mut encountered_shift = false;
            while let Some(c) = s.get(i) {
                if *c == ch('{') {
                    // 対応する '}' を探す
                    let Some(offset) = s.iter().skip(i).position(|x| *x == ch('}')) else {
                        errors.push(FormatError {
                            line: line_index,
                            error: FormatErrorCase::UnclosedBrace,
                        });
                        break;
                    };
                    let end = i + offset;
                    let token = join(s.get(i + 1..end).unwrap_or_default());
                    // token の中の入れ子の '{'
                    if characters(&token).contains(&ch('{')) {
                        errors.push(FormatError {
                            line: line_index,
                            error: FormatErrorCase::UnclosedBrace,
                        });
                    } else {
                        let known: &[&str] = if side == Side::Key {
                            &KNOWN_KEY_TOKENS
                        } else {
                            &KNOWN_VALUE_TOKENS
                        };
                        if !known.iter().any(|k| str_eq(k, &token)) {
                            errors.push(FormatError {
                                line: line_index,
                                error: FormatErrorCase::UnknownBraceToken {
                                    token: token.clone(),
                                    side,
                                },
                            });
                        }
                        if side == Side::Key
                            && (str_eq(&token, "shift 0") || str_eq(&token, "shift _"))
                        {
                            encountered_shift = true;
                            // 部分文字列の末尾にあるときだけ有効
                            if end + 1 != s.len() {
                                all_shift_at_tail = false;
                            }
                        }
                    }
                    i = end + 1;
                } else {
                    i += 1;
                }
            }
            (all_shift_at_tail, encountered_shift)
        }

        let mut errors: Vec<FormatError> = Vec::new();
        let tab = ch('\t');
        // 重複の検出（最初に出た行）
        let mut first_seen: HashMap<Vec<KeyElement>, usize> = HashMap::new();

        for (line_no, raw_line) in components_by_newlines(content).into_iter().enumerate() {
            // 空行は無視
            if raw_line.chars().all(is_whitespace_set) {
                continue;
            }
            let line = characters(raw_line);

            // タブはちょうど 1 つのはず
            let tab_count = line.iter().filter(|c| **c == tab).count();
            if tab_count != 1 {
                errors.push(FormatError {
                    line: line_no,
                    error: FormatErrorCase::InvalidTabCount { found: tab_count },
                });
            }

            let parts = split_chars(&line, &tab, Some(1), false);
            let (Some(key_str), Some(value_str), 2) = (parts.first(), parts.get(1), parts.len())
            else {
                continue;
            };

            // 波括弧とトークンの検査
            let (all_shift_at_tail, encountered_shift) =
                scan_braces(key_str, Side::Key, line_no, &mut errors);
            scan_braces(value_str, Side::Value, line_no, &mut errors);
            if encountered_shift && !all_shift_at_tail {
                let token = if contains_sequence(key_str, &characters("{shift 0}")) {
                    "shift 0"
                } else if contains_sequence(key_str, &characters("{shift _}")) {
                    "shift _"
                } else {
                    "shift"
                };
                errors.push(FormatError {
                    line: line_no,
                    error: FormatErrorCase::ShiftTokenNotAtTail {
                        token: token.to_owned(),
                    },
                });
            }

            // 解釈したキーで重複を調べる
            let parsed_key = Self::parse_key(key_str);
            let _parsed_value = Self::parse_value(value_str);
            if let Some(&first_line) = first_seen.get(&parsed_key) {
                errors.push(FormatError {
                    line: line_no,
                    error: FormatErrorCase::DuplicateRule {
                        first_defined_at: first_line,
                    },
                });
            } else {
                first_seen.insert(parsed_key, line_no);
            }
        }

        if errors.is_empty() {
            FormatReport::FullyValid
        } else {
            FormatReport::InvalidLines(errors)
        }
    }
}

#[cfg(test)]
mod swift_newlines_tests {
    /// `tests/golden/newlines.json`（Swift 6.4.3 の実測）: `[入力, components(separatedBy: .newlines)]`
    #[test]
    fn components_separated_by_newlines_match_swift() {
        let cases: Vec<(String, Vec<String>)> =
            serde_json::from_str(include_str!("../../tests/golden/newlines.json")).unwrap();
        assert!(cases.len() > 50);
        let bad: Vec<_> = cases
            .iter()
            .filter_map(|(input, want)| {
                let got: Vec<String> = super::components_by_newlines(input)
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                (got != *want).then(|| format!("{input:?}: swift={want:?} rust={got:?}"))
            })
            .collect();
        assert!(
            bad.is_empty(),
            "{} 件が不一致:\n{}",
            bad.len(),
            bad.join("\n")
        );
    }
}
