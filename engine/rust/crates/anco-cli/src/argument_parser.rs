//! swift-argument-parser（`ArgumentParser`）のうち anco が使う部分の移植。
//!
//! 元は `SplitArguments.swift`・`ArgumentSet.swift`（`LenientParser`）・`CommandParser.swift`・
//! `MessageInfo.swift`・`UsageGenerator.swift`（`ErrorMessageGenerator`）・`StringExtensions.swift`。
//! anco の引数は `@Option`（既定の解析戦略）・`@Flag`（真偽）・`@Argument`（1 個）だけなので、その範囲を忠実に移す。
//! 解析の途中で起きる誤りの順序と文言も ArgumentParser と同じにする（記録した 577 件で確かめている）。

use std::collections::BTreeSet;

use swift_utils::{characters, nfc};

/// `Name`
#[derive(Clone, Debug)]
pub enum Name {
    Long(String),
    Short(String),
    LongWithSingleDash(String),
}

impl Name {
    /// `Name.init(_ baseName: Substring)`（`baseName` は `-` で始まる）
    fn from_base(base: &str) -> Self {
        if let Some(rest) = base.strip_prefix("--") {
            return Self::Long(rest.to_owned());
        }
        let chars = characters(base);
        if chars.len() == 2
            && let Some(last) = chars.last()
        {
            return Self::Short(last.as_str().to_owned());
        }
        Self::LongWithSingleDash(base.strip_prefix('-').unwrap_or(base).to_owned())
    }

    fn kind(&self) -> u8 {
        match self {
            Self::Long(_) => 0,
            Self::Short(_) => 1,
            Self::LongWithSingleDash(_) => 2,
        }
    }

    fn text(&self) -> &str {
        match self {
            Self::Long(text) | Self::Short(text) | Self::LongWithSingleDash(text) => text,
        }
    }

    /// `synopsisString`
    #[must_use]
    pub fn synopsis(&self) -> String {
        match self {
            Self::Long(text) => format!("--{text}"),
            Self::Short(text) | Self::LongWithSingleDash(text) => format!("-{text}"),
        }
    }

    fn is_short(&self) -> bool {
        matches!(self, Self::Short(_))
    }
}

impl PartialEq for Name {
    /// Swift の `String` / `Character` の `==`（正規等価）
    fn eq(&self, other: &Self) -> bool {
        self.kind() == other.kind() && nfc(self.text()) == nfc(other.text())
    }
}

impl Eq for Name {}

/// `ParsedArgument`
#[derive(Clone, Debug)]
pub struct ParsedArgument {
    pub name: Name,
    pub value: Option<String>,
}

impl ParsedArgument {
    /// `description`
    fn description(&self) -> String {
        match &self.value {
            None => self.name.synopsis(),
            Some(value) => format!("{}={value}", self.name.synopsis()),
        }
    }

    /// `subarguments`（`-abc` を `-a -b -c` に分けたもの）
    fn subarguments(&self) -> Vec<(usize, ParsedArgument)> {
        if self.value.is_some() {
            return Vec::new();
        }
        match &self.name {
            Name::LongWithSingleDash(base) => characters(base)
                .into_iter()
                .enumerate()
                .map(|(index, c)| {
                    (
                        index,
                        ParsedArgument {
                            name: Name::Short(c.as_str().to_owned()),
                            value: None,
                        },
                    )
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// `SplitArguments.SubIndex`
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SubIndex {
    Complete,
    Sub(usize),
}

/// `SplitArguments.Index`
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Index {
    pub input: usize,
    pub sub: SubIndex,
}

impl Index {
    fn complete(self) -> Self {
        Self {
            input: self.input,
            sub: SubIndex::Complete,
        }
    }
}

#[derive(Clone, Debug)]
enum ElementValue {
    Option(ParsedArgument),
    Value(String),
    Terminator,
}

#[derive(Clone, Debug)]
struct Element {
    value: ElementValue,
    index: Index,
}

impl Element {
    fn is_value(&self) -> bool {
        matches!(self.value, ElementValue::Value(_))
    }

    fn is_terminator(&self) -> bool {
        matches!(self.value, ElementValue::Terminator)
    }
}

/// `ParserError`（anco の引数で起きうるもの）
#[derive(Clone, Debug)]
pub enum ParserError {
    UnknownOption(Name),
    InvalidOption(String),
    MissingValueForOption(Name),
    MissingValueOrUnknownCompositeOption {
        short: Name,
        composite: Name,
    },
    UnexpectedValueForOption(Name, String),
    UnexpectedExtraValues(Vec<String>),
    UnableToParseValue {
        name: Option<Name>,
        value: String,
        key: &'static str,
    },
}

/// `SplitArguments`
#[derive(Clone, Debug)]
pub struct SplitArguments {
    elements: Vec<Element>,
    original_input: Vec<String>,
}

/// `parseIndividualArg(_:at:)`
fn parse_individual_arg(arg: &str, position: usize) -> Result<Vec<Element>, ParserError> {
    let index = Index {
        input: position,
        sub: SubIndex::Complete,
    };
    let chars = characters(arg);
    let non_dash = chars.iter().position(|c| c.as_str() != "-");
    if let Some(non_dash) = non_dash {
        let remainder: String = chars
            .iter()
            .skip(non_dash)
            .map(swift_utils::Character::as_str)
            .collect();
        match non_dash {
            0 => Ok(vec![Element {
                value: ElementValue::Value(arg.to_owned()),
                index,
            }]),
            1 => {
                let parsed = long_arg_remainder(&remainder, |name| {
                    let name_chars = characters(name);
                    match name_chars.as_slice() {
                        [only] => Name::Short(only.as_str().to_owned()),
                        _ => Name::LongWithSingleDash(name.to_owned()),
                    }
                })?;
                let parts = parsed.subarguments();
                match parts.len() {
                    0 => Ok(vec![Element {
                        value: ElementValue::Option(parsed),
                        index,
                    }]),
                    1 => {
                        let first = characters(&remainder)
                            .into_iter()
                            .next()
                            .map(|c| c.as_str().to_owned())
                            .unwrap_or_default();
                        Ok(vec![Element {
                            value: ElementValue::Option(ParsedArgument {
                                name: Name::Short(first),
                                value: None,
                            }),
                            index,
                        }])
                    }
                    _ => {
                        let mut result = vec![Element {
                            value: ElementValue::Option(parsed),
                            index,
                        }];
                        for (sub, argument) in parts {
                            result.push(Element {
                                value: ElementValue::Option(argument),
                                index: Index {
                                    input: position,
                                    sub: SubIndex::Sub(sub),
                                },
                            });
                        }
                        Ok(result)
                    }
                }
            }
            2 => {
                // `ParsedArgument(arg)`: 最初の `=` で分ける。値が空なら名前だけ。
                let (base, value) = match arg.split_once('=') {
                    Some((base, value)) => (base, value),
                    None => (arg, ""),
                };
                let name = Name::from_base(base);
                let value = if value.is_empty() {
                    None
                } else {
                    Some(value.to_owned())
                };
                Ok(vec![Element {
                    value: ElementValue::Option(ParsedArgument { name, value }),
                    index,
                }])
            }
            _ => Err(ParserError::InvalidOption(arg.to_owned())),
        }
    } else {
        match chars.len() {
            0 | 1 => Ok(vec![Element {
                value: ElementValue::Value(arg.to_owned()),
                index,
            }]),
            2 => Ok(vec![Element {
                value: ElementValue::Terminator,
                index,
            }]),
            _ => Err(ParserError::InvalidOption(arg.to_owned())),
        }
    }
}

/// `ParsedArgument.init(longArgRemainder:makeName:)`
fn long_arg_remainder(
    remainder: &str,
    make_name: impl Fn(&str) -> Name,
) -> Result<ParsedArgument, ParserError> {
    if let Some((name, value)) = remainder.split_once('=') {
        if name.is_empty() {
            return Err(ParserError::InvalidOption(make_name(remainder).synopsis()));
        }
        Ok(ParsedArgument {
            name: make_name(name),
            value: Some(value.to_owned()),
        })
    } else {
        Ok(ParsedArgument {
            name: make_name(remainder),
            value: None,
        })
    }
}

impl SplitArguments {
    /// `init(arguments:)`
    ///
    /// # Errors
    /// `---x` のように、オプションとして読めない引数があるとき。
    pub fn new(arguments: &[String]) -> Result<Self, ParserError> {
        let mut elements = Vec::new();
        let mut position = 0;
        let mut iter = arguments.iter();
        for arg in iter.by_ref() {
            let parsed = parse_individual_arg(arg, position)?;
            let is_terminator = parsed.first().is_some_and(Element::is_terminator);
            elements.extend(parsed);
            position += 1;
            if is_terminator {
                break;
            }
        }
        for arg in iter {
            elements.push(Element {
                value: ElementValue::Value(arg.clone()),
                index: Index {
                    input: position,
                    sub: SubIndex::Complete,
                },
            });
            position += 1;
        }
        Ok(Self {
            elements,
            original_input: arguments.to_vec(),
        })
    }

    fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }

    /// `containsNonTerminatorArguments`
    fn contains_non_terminator_arguments(&self) -> bool {
        match self.elements.as_slice() {
            [] => false,
            [only] => !only.is_terminator(),
            _ => true,
        }
    }

    fn original(&self, index: Index) -> String {
        self.original_input
            .get(index.input)
            .cloned()
            .unwrap_or_default()
    }

    /// `position(after:)`
    fn position_after(&self, origin: Index) -> Option<usize> {
        self.elements.iter().position(|e| e.index > origin)
    }

    /// `hasTerminatorBetween`
    fn has_terminator_between(&self, current: Index, target: Index) -> bool {
        self.elements.iter().any(|e| {
            e.is_terminator() && e.index.input > current.input && e.index.input < target.input
        })
    }

    /// `popNextElementIfValue(after:)`
    fn pop_next_element_if_value_after(&mut self, origin: Index) -> Option<(Index, String)> {
        let start = self.position_after(origin)?;
        let element_index = self
            .elements
            .iter()
            .enumerate()
            .skip(start)
            .find(|(_, e)| e.index.sub == SubIndex::Complete)
            .map(|(i, _)| i)?;
        let element = self.elements.get(element_index)?;
        let ElementValue::Value(value) = &element.value else {
            return None;
        };
        let value = value.clone();
        let target = element.index;
        if self.has_terminator_between(origin, target) {
            return None;
        }
        self.elements.remove(element_index);
        Some((target, value))
    }

    /// `popNext()`
    fn pop_next(&mut self) -> Option<Element> {
        if self.elements.is_empty() {
            None
        } else {
            Some(self.elements.remove(0))
        }
    }

    /// `remove(at position: Index)`
    fn remove_index(&mut self, position: Index) {
        if self.is_empty() {
            return;
        }
        let mut start = 0;
        while let Some(element) = self.elements.get(start) {
            if element.index.input == position.input {
                break;
            }
            if element.index.input > position.input {
                return;
            }
            start += 1;
        }
        if start >= self.elements.len() {
            return;
        }
        if position.sub == SubIndex::Complete {
            let end = self
                .elements
                .iter()
                .enumerate()
                .skip(start)
                .find(|(_, e)| e.index.input != position.input)
                .map_or(self.elements.len(), |(i, _)| i);
            self.elements.drain(start..end);
        } else {
            if self
                .elements
                .get(start)
                .is_some_and(|e| e.index.sub == SubIndex::Complete)
            {
                self.elements.remove(start);
            }
            let sub = self
                .elements
                .iter()
                .enumerate()
                .skip(start)
                .find(|(_, e)| e.index == position)
                .map(|(i, _)| i);
            if let Some(sub) = sub {
                self.elements.remove(sub);
            }
        }
    }

    /// `removeAll(in:)`
    fn remove_all(&mut self, origins: &BTreeSet<Index>) {
        for origin in origins {
            self.remove_index(*origin);
        }
    }

    /// `coalescedExtraElements()`
    fn coalesced_extra_elements(&self) -> Vec<String> {
        let complete_inputs: Vec<usize> = self
            .elements
            .iter()
            .filter(|e| e.index.sub == SubIndex::Complete)
            .map(|e| e.index.input)
            .collect();
        self.elements
            .iter()
            .filter(|e| {
                if e.is_terminator() {
                    return false;
                }
                match e.index.sub {
                    SubIndex::Complete => true,
                    SubIndex::Sub(_) => !complete_inputs.contains(&e.index.input),
                }
            })
            .map(|e| match e.index.sub {
                SubIndex::Complete => self.original(e.index),
                SubIndex::Sub(_) => match &e.value {
                    ElementValue::Option(option) => option.description(),
                    _ => self.original(e.index),
                },
            })
            .collect()
    }

    /// 名前が `--<name>` のオプションがあるか
    #[must_use]
    pub fn contains_long(&self, name: &str) -> bool {
        self.contains_any_of(&[Name::Long(name.to_owned())])
    }

    /// 残りがすべて値のときだけ、その列
    #[must_use]
    pub fn values_only(&self) -> Option<Vec<String>> {
        self.elements
            .iter()
            .map(|e| e.is_value().then(|| self.original(e.index)))
            .collect()
    }

    /// `contains(anyOf:)`
    fn contains_any_of(&self, names: &[Name]) -> bool {
        self.elements.iter().any(|e| match &e.value {
            ElementValue::Option(option) => names.contains(&option.name),
            _ => false,
        })
    }
}

/// 値の型
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueType {
    String,
    Int,
    Double,
    Float,
    /// `ExpressibleByArgument` の列挙型（`rawValue` のどれか）
    OneOf(&'static [&'static str]),
}

/// 引数の種類
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Option(ValueType),
    Flag,
    Positional,
    /// `@Argument var x: [String]`（残りの値を全部受ける）
    PositionalArray,
}

/// `ArgumentDefinition`
#[derive(Clone, Debug)]
pub struct ArgumentDefinition {
    pub key: &'static str,
    pub names: Vec<Name>,
    pub kind: Kind,
    pub value_name: &'static str,
    pub help: &'static str,
}

impl ArgumentDefinition {
    #[must_use]
    pub fn option(
        key: &'static str,
        names: Vec<Name>,
        value_type: ValueType,
        help: &'static str,
    ) -> Self {
        Self {
            key,
            names,
            kind: Kind::Option(value_type),
            value_name: key,
            help,
        }
    }

    #[must_use]
    pub fn flag(key: &'static str, names: Vec<Name>, help: &'static str) -> Self {
        Self {
            key,
            names,
            kind: Kind::Flag,
            value_name: key,
            help,
        }
    }

    #[must_use]
    pub fn positional_array(
        key: &'static str,
        value_name: &'static str,
        help: &'static str,
    ) -> Self {
        Self {
            key,
            names: Vec::new(),
            kind: Kind::PositionalArray,
            value_name,
            help,
        }
    }

    #[must_use]
    pub fn positional(key: &'static str, value_name: &'static str, help: &'static str) -> Self {
        Self {
            key,
            names: Vec::new(),
            kind: Kind::Positional,
            value_name,
            help,
        }
    }
}

/// 解析した値
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Flag,
    Str(String),
    Int(i64),
    Double(f64),
    Float(f32),
    Strs(Vec<String>),
}

/// `ParsedValues`
#[derive(Clone, Debug, Default)]
pub struct ParsedValues {
    values: Vec<(&'static str, Value)>,
}

impl ParsedValues {
    fn set(&mut self, key: &'static str, value: Value) {
        if let Some(slot) = self.values.iter_mut().find(|(k, _)| *k == key) {
            slot.1 = value;
        } else {
            self.values.push((key, value));
        }
    }

    fn get(&self, key: &str) -> Option<&Value> {
        self.values.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    /// `@Flag` の値
    #[must_use]
    pub fn flag(&self, key: &str) -> bool {
        matches!(self.get(key), Some(Value::Flag))
    }

    /// `String` の `@Option` / `@Argument`
    #[must_use]
    pub fn string(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(Value::Str(value)) => Some(value),
            _ => None,
        }
    }

    /// `[String]` の `@Argument`
    #[must_use]
    pub fn strings(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Some(Value::Strs(values)) => values.clone(),
            _ => Vec::new(),
        }
    }

    #[must_use]
    pub fn int(&self, key: &str) -> Option<i64> {
        match self.get(key) {
            Some(Value::Int(value)) => Some(*value),
            _ => None,
        }
    }

    #[must_use]
    pub fn double(&self, key: &str) -> Option<f64> {
        match self.get(key) {
            Some(Value::Double(value)) => Some(*value),
            _ => None,
        }
    }

    #[must_use]
    pub fn float(&self, key: &str) -> Option<f32> {
        match self.get(key) {
            Some(Value::Float(value)) => Some(*value),
            _ => None,
        }
    }
}

fn transform(value_type: ValueType, text: &str) -> Option<Value> {
    match value_type {
        ValueType::String => Some(Value::Str(text.to_owned())),
        ValueType::Int => text.parse::<i64>().ok().map(Value::Int),
        ValueType::Double => swift_utils::float_parse::swift_double(text).map(Value::Double),
        ValueType::Float => swift_utils::float_parse::swift_float(text).map(Value::Float),
        ValueType::OneOf(raw_values) => raw_values
            .contains(&text)
            .then(|| Value::Str(text.to_owned())),
    }
}

fn first_matching<'a>(
    set: &'a [ArgumentDefinition],
    name: &Name,
) -> Option<&'a ArgumentDefinition> {
    set.iter().find(|d| d.names.contains(name))
}

/// `errorForMissingValue`
fn error_for_missing_value(
    input: &SplitArguments,
    origin: Index,
    parsed: &ParsedArgument,
) -> ParserError {
    if origin.sub != SubIndex::Complete {
        let original = input.original(origin.complete());
        return ParserError::MissingValueOrUnknownCompositeOption {
            short: parsed.name.clone(),
            composite: Name::from_base(&original),
        };
    }
    ParserError::MissingValueForOption(parsed.name.clone())
}

/// `LenientParser.parse()`: 解析した値と、使った入力の位置。
///
/// # Errors
/// 値が足りない・読めない・フラグに値が付いているとき。
pub fn lenient_parse(
    set: &[ArgumentDefinition],
    split: &SplitArguments,
) -> Result<(ParsedValues, BTreeSet<Index>), ParserError> {
    let mut input = split.clone();
    let mut result = ParsedValues::default();
    let mut all_used: BTreeSet<Index> = BTreeSet::new();

    while let Some(next) = input.pop_next() {
        let mut used: BTreeSet<Index> = BTreeSet::new();
        let origin = next.index;
        if let ElementValue::Option(parsed) = &next.value
            && let Some(argument) = first_matching(set, &parsed.name)
        {
            match argument.kind {
                Kind::Flag => {
                    if let Some(value) = &parsed.value {
                        return Err(ParserError::UnexpectedValueForOption(
                            parsed.name.clone(),
                            value.clone(),
                        ));
                    }
                    result.set(argument.key, Value::Flag);
                    used.insert(origin);
                }
                Kind::Option(value_type) => {
                    // `.default` の解析戦略
                    let (origins, text): (Vec<Index>, String) = if let Some(value) = &parsed.value {
                        (vec![origin], value.clone())
                    } else if let Some((origin2, value)) =
                        input.pop_next_element_if_value_after(origin)
                    {
                        (vec![origin, origin2], value)
                    } else {
                        return Err(error_for_missing_value(&input, origin, parsed));
                    };
                    let Some(value) = transform(value_type, &text) else {
                        return Err(ParserError::UnableToParseValue {
                            name: Some(parsed.name.clone()),
                            value: text,
                            key: argument.key,
                        });
                    };
                    result.set(argument.key, value);
                    used.extend(origins);
                }
                Kind::Positional | Kind::PositionalArray => {}
            }
        }
        input.remove_all(&used);
        all_used.extend(used);
    }

    // 位置引数
    let mut unused = split.clone();
    unused.remove_all(&all_used);
    let mut stack: Vec<Element> = unused
        .elements
        .iter()
        .filter(|e| e.index.sub == SubIndex::Complete)
        .cloned()
        .collect();
    stack.reverse();
    for argument in set
        .iter()
        .filter(|d| matches!(d.kind, Kind::Positional | Kind::PositionalArray))
    {
        if argument.kind == Kind::PositionalArray {
            let mut texts = Vec::new();
            while let Some(element) = stack.pop() {
                if element.is_value() {
                    texts.push(split.original(element.index));
                    all_used.insert(element.index);
                }
            }
            if !texts.is_empty() {
                result.set(argument.key, Value::Strs(texts));
            }
            break;
        }
        let mut found = None;
        while let Some(element) = stack.pop() {
            if element.is_value() {
                found = Some(element);
                break;
            }
        }
        let Some(element) = found else {
            break;
        };
        let text = split.original(element.index);
        result.set(argument.key, Value::Str(text));
        all_used.insert(element.index);
    }
    Ok((result, all_used))
}

/// `CommandParser.checkForBuiltInFlags` の結果
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltInFlag {
    None,
    Help,
    DumpHelp,
}

/// `checkForBuiltInFlags(_:requireSoloArgument:)`
#[must_use]
pub fn check_for_built_in_flags(
    split: &SplitArguments,
    require_solo_argument: bool,
) -> BuiltInFlag {
    if require_solo_argument {
        let Some(first) = split.elements.first() else {
            return BuiltInFlag::None;
        };
        if split
            .elements
            .iter()
            .any(|e| e.index.input != first.index.input)
        {
            return BuiltInFlag::None;
        }
    }
    let help = [Name::Short("h".to_owned()), Name::Long("help".to_owned())];
    if split.contains_any_of(&help) {
        return BuiltInFlag::Help;
    }
    if split.contains_any_of(&[Name::Long("help-hidden".to_owned())]) {
        return BuiltInFlag::Help;
    }
    if split.contains_any_of(&[Name::Long("experimental-dump-help".to_owned())]) {
        return BuiltInFlag::DumpHelp;
    }
    BuiltInFlag::None
}

/// `consumeNextCommand` のための、先頭の値。
#[must_use]
pub fn peek_first_value(split: &SplitArguments) -> Option<String> {
    let first = split.elements.first()?;
    if first.is_value() {
        Some(split.original(first.index))
    } else {
        None
    }
}

/// 先頭の値を取り除く（`popNextValue()`）。
pub fn pop_first_value(split: &mut SplitArguments) {
    if let Some(position) = split.elements.iter().position(Element::is_value) {
        split.elements.remove(position);
    }
}

/// `extractLastParsedValue` の「使い切っていない」ときの誤り。
///
/// # Errors
/// 残りがあるとき。
pub fn check_leftover(split: &SplitArguments) -> Result<(), ParserError> {
    if !split.contains_non_terminator_arguments() {
        return Ok(());
    }
    for element in &split.elements {
        if let ElementValue::Option(argument) = &element.value {
            return Err(ParserError::UnknownOption(argument.name.clone()));
        }
    }
    Err(ParserError::UnexpectedExtraValues(
        split.coalesced_extra_elements(),
    ))
}

/// 解析した後に、使った入力を取り除く（`split.removeAll(in: decoder.usedOrigins)`）。
pub fn remove_used(split: &mut SplitArguments, used: &BTreeSet<Index>) {
    split.remove_all(used);
}

/// `String.editDistance(to:)`（レーベンシュタイン距離。`Character` 単位）
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<String> = characters(a)
        .iter()
        .map(|c| nfc(c.as_str()).into_owned())
        .collect();
    let b: Vec<String> = characters(b)
        .iter()
        .map(|c| nfc(c.as_str()).into_owned())
        .collect();
    if a.is_empty() || b.is_empty() {
        return a.len().max(b.len());
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            let substitution = previous.get(j).copied().unwrap_or(0) + usize::from(x != y);
            let deletion = previous.get(j + 1).copied().unwrap_or(0) + 1;
            let insertion = current.last().copied().unwrap_or(0) + 1;
            current.push(substitution.min(deletion).min(insertion));
        }
        previous = current;
    }
    previous.last().copied().unwrap_or(0)
}

/// `unknownOptionMessage`
fn unknown_option_message(set: &[ArgumentDefinition], name: &Name) -> String {
    if name.is_short() {
        return format!("Unknown option '{}'", name.synopsis());
    }
    let target = name.synopsis();
    let mut best: Option<(usize, String)> = None;
    for candidate in set.iter().flat_map(|d| d.names.iter()) {
        if candidate.is_short() {
            continue;
        }
        let synopsis = candidate.synopsis();
        let distance = edit_distance(&synopsis, &target);
        if distance >= 4 {
            continue;
        }
        let better = match &best {
            None => true,
            Some((best_distance, _)) => distance < *best_distance,
        };
        if better {
            best = Some((distance, synopsis));
        }
    }
    match best {
        Some((_, suggestion)) => {
            format!("Unknown option '{target}'. Did you mean '{suggestion}'?")
        }
        None => format!("Unknown option '{target}'"),
    }
}

fn definition_for_key<'a>(
    set: &'a [ArgumentDefinition],
    key: &str,
) -> Option<&'a ArgumentDefinition> {
    set.iter().find(|d| d.key == key)
}

fn missing_value_message(set: &[ArgumentDefinition], name: &Name) -> String {
    match set.iter().find(|d| d.names.contains(name)) {
        Some(definition) => format!(
            "Missing value for '{} <{}>'",
            name.synopsis(),
            definition.value_name
        ),
        None => format!("Missing value for '{}'", name.synopsis()),
    }
}

/// `ErrorMessageGenerator.makeErrorMessage()`
#[must_use]
pub fn error_message(set: &[ArgumentDefinition], error: &ParserError) -> String {
    match error {
        ParserError::UnknownOption(name) => unknown_option_message(set, name),
        ParserError::InvalidOption(text) => format!("Invalid option: {text}"),
        ParserError::MissingValueForOption(name) => missing_value_message(set, name),
        ParserError::MissingValueOrUnknownCompositeOption { short, composite } => format!(
            "{}\n   or: {} in '{}'",
            unknown_option_message(set, composite),
            missing_value_message(set, short),
            composite.synopsis()
        ),
        ParserError::UnexpectedValueForOption(name, value) => format!(
            "The option '{}' does not take any value, but '{value}' was specified.",
            name.synopsis()
        ),
        ParserError::UnexpectedExtraValues(values) => match values.as_slice() {
            [] => String::new(),
            [only] => format!("Unexpected argument '{only}'"),
            many => format!(
                "{} unexpected arguments: '{}'",
                many.len(),
                many.join("', '")
            ),
        },
        ParserError::UnableToParseValue { name, value, key } => {
            let value_name = definition_for_key(set, key).map(|d| d.value_name);
            match (name, value_name) {
                (Some(n), Some(v)) => {
                    format!(
                        "The value '{value}' is invalid for '{} <{v}>'",
                        n.synopsis()
                    )
                }
                (None, Some(v)) => format!("The value '{value}' is invalid for '<{v}>'"),
                (Some(n), None) => format!("The value '{value}' is invalid for '{}'", n.synopsis()),
                (None, None) => format!("The value '{value}' is invalid."),
            }
        }
    }
}

/// `ErrorMessageGenerator.makeHelpMessage()`
#[must_use]
pub fn help_message(set: &[ArgumentDefinition], error: &ParserError) -> String {
    match error {
        ParserError::UnableToParseValue { name, key, .. } => {
            let Some(definition) = definition_for_key(set, key) else {
                return String::new();
            };
            match name {
                Some(n) => format!(
                    "{} <{}>  {}",
                    n.synopsis(),
                    definition.value_name,
                    definition.help
                ),
                None => format!("<{}>  {}", definition.value_name, definition.help),
            }
        }
        ParserError::MissingValueForOption(name) => {
            match set.iter().find(|d| d.names.contains(name)) {
                Some(definition) => format!(
                    "{} <{}>  {}",
                    name.synopsis(),
                    definition.value_name,
                    definition.help
                ),
                None => String::new(),
            }
        }
        _ => String::new(),
    }
}

/// `MessageInfo.fullText` の `.validation`（`Error: ...\nHelp:  ...\nUsage: ...`）
#[must_use]
pub fn validation_text(message: &str, help: &str, usage: &str) -> String {
    let help_line = if help.is_empty() {
        String::new()
    } else {
        format!("Help:  {help}\n")
    };
    let error_line = if message.is_empty() {
        String::new()
    } else {
        format!("Error: {message}\n")
    };
    format!("{error_line}{help_line}{usage}")
}

/// `usageMessage()` + `See '<コマンド> --help' for more information.`
#[must_use]
pub fn usage_with_see(usage_line: &str, command_names: &str) -> String {
    format!("Usage: {usage_line}\n  See '{command_names} --help' for more information.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn edit_distance_is_levenshtein() {
        assert_eq!(edit_distance("--top", "--top_n"), 2);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("same", "same"), 0);
    }

    #[test]
    fn split_arguments_groups_short_options() {
        let split = SplitArguments::new(&args(&["-nn", "x"])).map(|s| s.elements.len());
        // `-nn` は全体と、`-n`・`-n` の 3 要素。`x` は値。
        assert_eq!(split.ok(), Some(4));
    }

    #[test]
    fn three_dashes_are_invalid() {
        assert!(matches!(
            SplitArguments::new(&args(&["---x"])),
            Err(ParserError::InvalidOption(_))
        ));
    }

    #[test]
    fn terminator_turns_the_rest_into_values() {
        let split = SplitArguments::new(&args(&["--", "-7", "--help"]));
        assert!(split.is_ok_and(|s| s.elements.iter().skip(1).all(Element::is_value)));
    }
}
