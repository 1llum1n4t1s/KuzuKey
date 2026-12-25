//! `ConverterAPI/TemplateData.swift`
//!
//! 元の `DateTemplateLiteral.previewString()` は `Date()` を読む。ここでは `preview_string_at` が時刻と UTC との差を
//! 引数に取り、`preview_string` が現在の時刻と時間帯でそれを呼ぶ。
//! 元の `TemplateData.save/load` は `documentDirectory`（OS の「書類」フォルダー）を使うので、保存先を引数に取る形にした。

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use swift_utils::number_description::double_description;
use swift_utils::{StringUtils, debug};

use super::date_format::{CalendarIdentifier, DateFormatter, LocaleIdentifier};
use super::random::{random_double_in, random_index, random_int_in};
use super::util::{
    drop_first, drop_last, has_prefix_string, has_suffix_string, mul_or_trap, parse_int,
    same_string, split_characters,
};

/// `TemplateLiteralType`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateLiteralType {
    Date,
    Random,
}

/// `TemplateLiteralProtocol`
pub trait TemplateLiteralProtocol: Send + Sync {
    /// `export()`
    fn export(&self) -> String;
    /// `previewString()`
    fn preview_string(&self) -> String;
}

/// `any TemplateLiteralProtocol`（元は存在型。種類は 2 つだけ）
#[derive(Clone, Debug)]
pub enum TemplateLiteral {
    Date(DateTemplateLiteral),
    Random(RandomTemplateLiteral),
}

impl TemplateLiteralProtocol for TemplateLiteral {
    fn export(&self) -> String {
        match self {
            Self::Date(literal) => literal.export(),
            Self::Random(literal) => literal.export(),
        }
    }

    fn preview_string(&self) -> String {
        match self {
            Self::Date(literal) => literal.preview_string(),
            Self::Random(literal) => literal.preview_string(),
        }
    }
}

/// `TemplateLiteralProtocol.parse(splited:key:)`
fn parse(splited: &[String], key: &str) -> String {
    let prefix = format!("{key}=\"");
    let first = splited
        .iter()
        .find(|item| has_prefix_string(item, &prefix))
        .cloned()
        .unwrap_or_default();
    let key_count = swift_utils::characters(key).len();
    let result = drop_last(&drop_first(&first, key_count + 2), 1);
    if has_suffix_string(&result, "\"") {
        return drop_last(&result, 1);
    }
    result
}

/// `TemplateData`
#[derive(Clone, Debug)]
pub struct TemplateData {
    pub name: String,
    pub literal: TemplateLiteral,
    pub literal_type: TemplateLiteralType,
}

impl TemplateData {
    /// `static let dataFileName`
    pub const DATA_FILE_NAME: &'static str = "user_templates.json";

    /// `init(template:name:)`
    #[must_use]
    pub fn new(template: &str, name: &str) -> Self {
        let rest = drop_first(template, 1);
        let literal = if has_prefix_string(&rest, "date") {
            DateTemplateLiteral::import(template).map(TemplateLiteral::Date)
        } else if has_prefix_string(&rest, "random") {
            RandomTemplateLiteral::import(template).map(TemplateLiteral::Random)
        } else {
            None
        };
        let literal = literal.unwrap_or_else(|| {
            debug!("不明", template, name);
            TemplateLiteral::Date(DateTemplateLiteral::example())
        });
        Self {
            name: name.to_owned(),
            literal_type: match literal {
                TemplateLiteral::Date(_) => TemplateLiteralType::Date,
                TemplateLiteral::Random(_) => TemplateLiteralType::Random,
            },
            literal,
        }
    }

    /// `previewString`
    #[must_use]
    pub fn preview_string(&self) -> String {
        self.literal.preview_string()
    }

    /// `encode(to:)`（キーは `template` と `name`）
    #[must_use]
    pub fn encode(&self) -> Value {
        json!({ "template": self.literal.export(), "name": self.name })
    }

    /// `init(from:)`
    ///
    /// # Errors
    /// `template` か `name` が無い・文字列でないとき。
    pub fn decode(value: &Value) -> Result<Self, String> {
        let template = value
            .get("template")
            .and_then(Value::as_str)
            .ok_or_else(|| "template".to_owned())?;
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "name".to_owned())?;
        Ok(Self::new(template, name))
    }

    /// `save(_:)`（保存先のフォルダーを引数に取る）
    pub fn save(data: &[Self], directory: &Path) {
        let json = Value::Array(data.iter().map(Self::encode).collect());
        let path = directory.join(Self::DATA_FILE_NAME);
        if let Err(error) = std::fs::write(&path, json.to_string().replace('/', "\\/")) {
            debug!("TemplateData.save", error);
        }
    }

    /// `load()`（読み込み元のフォルダーを引数に取る）
    #[must_use]
    pub fn load(directory: &Path) -> Vec<Self> {
        let path = directory.join(Self::DATA_FILE_NAME);
        let loaded = std::fs::read(&path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| crate::file_system::decode_json_bytes(&bytes))
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).map_err(|e| e.to_string()))
            .and_then(|value| match value {
                Value::Array(items) => items.iter().map(Self::decode).collect(),
                _ => Err("not an array".to_owned()),
            });
        match loaded {
            Ok(data) => data,
            Err(error) => {
                debug!("TemplateData.load", error);
                Self::default_templates()
            }
        }
    }

    /// `load()` の読み込めなかったときの既定の一覧
    #[must_use]
    pub fn default_templates() -> Vec<Self> {
        vec![
            Self::new("<random type=\"int\" value=\"1,6\">", "サイコロ"),
            Self::new("<random type=\"double\" value=\"0,1\">", "乱数"),
            Self::new("<random type=\"string\" value=\"大吉,吉,凶\">", "おみくじ"),
            Self::new(
                "<date format=\"yyyy年MM月dd日\" type=\"western\" language=\"ja_JP\" delta=\"0\" deltaunit=\"1\">",
                "今日",
            ),
            Self::new(
                "<date format=\"yyyy年MM月dd日\" type=\"western\" language=\"ja_JP\" delta=\"1\" deltaunit=\"86400\">",
                "明日",
            ),
            Self::new(
                "<date format=\"Gy年MM月dd日\" type=\"japanese\" language=\"ja_JP\" delta=\"0\" deltaunit=\"1\">",
                "和暦",
            ),
        ]
    }
}

/// `DateTemplateLiteral.CalendarType`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarType {
    Western,
    Japanese,
}

impl CalendarType {
    /// `rawValue`
    #[must_use]
    pub const fn raw_value(self) -> &'static str {
        match self {
            Self::Western => "western",
            Self::Japanese => "japanese",
        }
    }

    /// `init?(rawValue:)`
    #[must_use]
    pub fn from_raw_value(raw_value: &str) -> Option<Self> {
        match raw_value {
            "western" => Some(Self::Western),
            "japanese" => Some(Self::Japanese),
            _ => None,
        }
    }

    /// `identifier`
    #[must_use]
    pub const fn identifier(self) -> CalendarIdentifier {
        match self {
            Self::Western => CalendarIdentifier::Gregorian,
            Self::Japanese => CalendarIdentifier::Japanese,
        }
    }
}

/// `DateTemplateLiteral.Language`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English,
    Japanese,
}

impl Language {
    /// `rawValue`
    #[must_use]
    pub const fn raw_value(self) -> &'static str {
        match self {
            Self::English => "en_US",
            Self::Japanese => "ja_JP",
        }
    }

    /// `init?(rawValue:)`
    #[must_use]
    pub fn from_raw_value(raw_value: &str) -> Option<Self> {
        match raw_value {
            "en_US" => Some(Self::English),
            "ja_JP" => Some(Self::Japanese),
            _ => None,
        }
    }

    /// `identifier`
    #[must_use]
    pub const fn identifier(self) -> &'static str {
        self.raw_value()
    }

    const fn locale(self) -> LocaleIdentifier {
        match self {
            Self::English => LocaleIdentifier::EnUS,
            Self::Japanese => LocaleIdentifier::JaJP,
        }
    }
}

/// `DateTemplateLiteral`
#[derive(Clone, Debug)]
pub struct DateTemplateLiteral {
    pub format: String,
    pub calendar_type: CalendarType,
    pub language: Language,
    pub delta: String,
    pub delta_unit: i64,
}

impl PartialEq for DateTemplateLiteral {
    fn eq(&self, other: &Self) -> bool {
        same_string(&self.format, &other.format)
            && self.calendar_type == other.calendar_type
            && self.language == other.language
            && same_string(&self.delta, &other.delta)
            && self.delta_unit == other.delta_unit
    }
}

impl DateTemplateLiteral {
    /// `init(format:type:language:delta:deltaUnit:)`
    #[must_use]
    pub fn new(
        format: impl Into<String>,
        calendar_type: CalendarType,
        language: Language,
        delta: impl Into<String>,
        delta_unit: i64,
    ) -> Self {
        Self {
            format: format.into(),
            calendar_type,
            language,
            delta: delta.into(),
            delta_unit,
        }
    }

    /// `static let example`
    #[must_use]
    pub fn example() -> Self {
        Self::new(
            "yyyy年MM月dd日(EEE) a hh:mm:ss",
            CalendarType::Western,
            Language::Japanese,
            "0",
            1,
        )
    }

    /// `previewString()` の、時刻を引数にした版。
    ///
    /// `now_unix_seconds` は `Date()` に当たる UNIX 秒。`utc_offset` は、時間帯の UTC との差（秒）を、
    /// `delta` を足した後の時刻に対して返す関数。
    #[must_use]
    pub fn preview_string_at(
        &self,
        now_unix_seconds: f64,
        utc_offset: impl FnOnce(f64) -> i64,
    ) -> String {
        let formatter = DateFormatter::new(
            self.language.locale(),
            self.calendar_type.identifier(),
            self.format.clone(),
        );
        let advance = mul_or_trap(parse_int(&self.delta).unwrap_or(0), self.delta_unit);
        let target = now_unix_seconds + advance as f64;
        formatter.string(target, utc_offset(target))
    }

    /// `import(from:escaped:)`。元が停止する値（暦・言語が不明、ずらす秒数の桁あふれ）は `None`（ADR-056）
    #[must_use]
    pub fn import(string: &str) -> Option<Self> {
        let splited = split_characters(string, " ", true);
        let format = parse(&splited, "format");
        let calendar_type = parse(&splited, "type");
        let language = parse(&splited, "language");
        let delta = parse(&splited, "delta");
        let delta_unit = parse(&splited, "deltaunit");
        let delta_unit = parse_int(&delta_unit).unwrap_or(0);
        parse_int(&delta).unwrap_or(0).checked_mul(delta_unit)?;
        Some(Self {
            format: format.template_data_specific_unescaped(),
            calendar_type: CalendarType::from_raw_value(&calendar_type)?,
            language: Language::from_raw_value(&language)?,
            delta,
            delta_unit,
        })
    }
}

impl TemplateLiteralProtocol for DateTemplateLiteral {
    fn export(&self) -> String {
        format!(
            "<date format=\"{}\" type=\"{}\" language=\"{}\" delta=\"{}\" deltaunit=\"{}\">",
            self.format.template_data_specific_escaped(),
            self.calendar_type.raw_value(),
            self.language.identifier(),
            self.delta,
            self.delta_unit
        )
    }

    fn preview_string(&self) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0.0, |duration| duration.as_secs_f64());
        self.preview_string_at(now, local_utc_offset)
    }
}

/// 時間帯（この環境の時間帯）の、その時刻での UTC との差（秒）
fn local_utc_offset(unix_seconds: f64) -> i64 {
    // 扱える範囲の外は、近い端の差にする
    let edge = if unix_seconds < 0.0 {
        Timestamp::MIN
    } else {
        Timestamp::MAX
    };
    let time = Timestamp::from_second(unix_seconds.floor() as i64).unwrap_or(edge);
    i64::from(TimeZone::system().to_offset(time).seconds())
}

/// `RandomTemplateLiteral.ValueType`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueType {
    Int,
    Double,
    String,
}

impl ValueType {
    /// `rawValue`
    #[must_use]
    pub const fn raw_value(self) -> &'static str {
        match self {
            Self::Int => "int",
            Self::Double => "double",
            Self::String => "string",
        }
    }

    /// `init?(rawValue:)`
    #[must_use]
    pub fn from_raw_value(raw_value: &str) -> Option<Self> {
        match raw_value {
            "int" => Some(Self::Int),
            "double" => Some(Self::Double),
            "string" => Some(Self::String),
            _ => None,
        }
    }
}

/// `RandomTemplateLiteral.Value`
#[derive(Clone, Debug)]
pub enum RandomValue {
    Int { from: i64, to: i64 },
    Double { from: f64, to: f64 },
    String(Vec<String>),
}

impl PartialEq for RandomValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Int { from: a, to: b }, Self::Int { from: c, to: d }) => a == c && b == d,
            (Self::Double { from: a, to: b }, Self::Double { from: c, to: d }) => a == c && b == d,
            (Self::String(a), Self::String(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_string(x, y))
            }
            _ => false,
        }
    }
}

impl RandomValue {
    /// `type`
    #[must_use]
    pub const fn value_type(&self) -> ValueType {
        match self {
            Self::Int { .. } => ValueType::Int,
            Self::Double { .. } => ValueType::Double,
            Self::String(_) => ValueType::String,
        }
    }

    /// `string`
    #[must_use]
    pub fn string(&self) -> String {
        match self {
            Self::Int { from, to } => format!("{from},{to}"),
            Self::Double { from, to } => {
                format!("{},{}", double_description(*from), double_description(*to))
            }
            Self::String(strings) => strings
                .iter()
                .map(|item| item.template_data_specific_escaped())
                .collect::<Vec<_>>()
                .join(","),
        }
    }
}

/// `RandomTemplateLiteral`
#[derive(Clone, Debug, PartialEq)]
pub struct RandomTemplateLiteral {
    pub value: RandomValue,
}

/// `Double(_:)`（`String` から。前後の空白は読まない）
fn parse_double(string: &str) -> Option<f64> {
    swift_utils::float_parse::swift_double(string)
}

impl RandomTemplateLiteral {
    /// `init(value:)`
    #[must_use]
    pub const fn new(value: RandomValue) -> Self {
        Self { value }
    }

    /// `import(from:escaped:)`。元が停止する値（型が不明、値の欠け、乱数の範囲にできない数値）は `None`（ADR-056）
    #[must_use]
    pub fn import(string: &str) -> Option<Self> {
        let splited = split_characters(string, " ", true);
        let value_type = parse(&splited, "type");
        let value_string = parse(&splited, "value").template_data_specific_unescaped();
        let value_type = ValueType::from_raw_value(&value_type)?;
        let value = match value_type {
            ValueType::Int => {
                let splited = split_characters(&value_string, ",", true);
                let from = parse_int(splited.first()?).unwrap_or(0);
                let to = parse_int(splited.get(1)?).unwrap_or(0);
                if from > to {
                    return None;
                }
                RandomValue::Int { from, to }
            }
            ValueType::Double => {
                let splited = split_characters(&value_string, ",", true);
                let from = parse_double(splited.first()?)?;
                let to = parse_double(splited.get(1)?)?;
                // NaN・無限・逆順と、幅があふれる範囲は乱数を引けない
                if !(from <= to && (to - from).is_finite()) {
                    return None;
                }
                RandomValue::Double { from, to }
            }
            ValueType::String => {
                // `components(separatedBy: ",")`: 空の要素も残す
                RandomValue::String(value_string.split(',').map(str::to_owned).collect())
            }
        };
        Some(Self { value })
    }
}

impl TemplateLiteralProtocol for RandomTemplateLiteral {
    fn export(&self) -> String {
        format!(
            "<random type=\"{}\" value=\"{}\">",
            self.value.value_type().raw_value(),
            self.value.string().template_data_specific_escaped()
        )
    }

    fn preview_string(&self) -> String {
        match &self.value {
            RandomValue::Int { from, to } => random_int_in(*from, *to).to_string(),
            RandomValue::Double { from, to } => double_description(random_double_in(*from, *to)),
            RandomValue::String(strings) => random_index(strings.len())
                .and_then(|index| strings.get(index).cloned())
                .unwrap_or_else(|| "データ無し".to_owned()),
        }
    }
}
