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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateLiteralType {
    Date,
    Random,
}

pub trait TemplateLiteralProtocol: Send + Sync {
    fn export(&self) -> String;
    fn preview_string(&self) -> String;
}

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

#[derive(Clone, Debug)]
pub struct TemplateData {
    pub name: String,
    pub literal: TemplateLiteral,
    pub literal_type: TemplateLiteralType,
}

impl TemplateData {
    pub const DATA_FILE_NAME: &'static str = "user_templates.json";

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

    #[must_use]
    pub fn preview_string(&self) -> String {
        self.literal.preview_string()
    }

    #[must_use]
    pub fn encode(&self) -> Value {
        json!({ "template": self.literal.export(), "name": self.name })
    }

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

    pub fn save(data: &[Self], directory: &Path) {
        let json = Value::Array(data.iter().map(Self::encode).collect());
        let path = directory.join(Self::DATA_FILE_NAME);
        if let Err(error) = std::fs::write(&path, json.to_string().replace('/', "\\/")) {
            debug!("TemplateData.save", error);
        }
    }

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarType {
    Western,
    Japanese,
}

impl CalendarType {
    #[must_use]
    pub const fn raw_value(self) -> &'static str {
        match self {
            Self::Western => "western",
            Self::Japanese => "japanese",
        }
    }

    #[must_use]
    pub fn from_raw_value(raw_value: &str) -> Option<Self> {
        match raw_value {
            "western" => Some(Self::Western),
            "japanese" => Some(Self::Japanese),
            _ => None,
        }
    }

    #[must_use]
    pub const fn identifier(self) -> CalendarIdentifier {
        match self {
            Self::Western => CalendarIdentifier::Gregorian,
            Self::Japanese => CalendarIdentifier::Japanese,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English,
    Japanese,
}

impl Language {
    #[must_use]
    pub const fn raw_value(self) -> &'static str {
        match self {
            Self::English => "en_US",
            Self::Japanese => "ja_JP",
        }
    }

    #[must_use]
    pub fn from_raw_value(raw_value: &str) -> Option<Self> {
        match raw_value {
            "en_US" => Some(Self::English),
            "ja_JP" => Some(Self::Japanese),
            _ => None,
        }
    }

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

fn local_utc_offset(unix_seconds: f64) -> i64 {
    let edge = if unix_seconds < 0.0 {
        Timestamp::MIN
    } else {
        Timestamp::MAX
    };
    let time = Timestamp::from_second(unix_seconds.floor() as i64).unwrap_or(edge);
    i64::from(TimeZone::system().to_offset(time).seconds())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueType {
    Int,
    Double,
    String,
}

impl ValueType {
    #[must_use]
    pub const fn raw_value(self) -> &'static str {
        match self {
            Self::Int => "int",
            Self::Double => "double",
            Self::String => "string",
        }
    }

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
    #[must_use]
    pub const fn value_type(&self) -> ValueType {
        match self {
            Self::Int { .. } => ValueType::Int,
            Self::Double { .. } => ValueType::Double,
            Self::String(_) => ValueType::String,
        }
    }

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

#[derive(Clone, Debug, PartialEq)]
pub struct RandomTemplateLiteral {
    pub value: RandomValue,
}

fn parse_double(string: &str) -> Option<f64> {
    swift_utils::float_parse::swift_double(string)
}

impl RandomTemplateLiteral {
    #[must_use]
    pub const fn new(value: RandomValue) -> Self {
        Self { value }
    }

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
                if !(from <= to && (to - from).is_finite()) {
                    return None;
                }
                RandomValue::Double { from, to }
            }
            ValueType::String => {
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
