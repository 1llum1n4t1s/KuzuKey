//! `JSONEncoder`（`.prettyPrinted` + `.sortedKeys`）と `JSONDecoder` の、`anco evaluate` が使う範囲。

use swift_utils::number_description::double_description;

/// 出力する JSON の値
#[derive(Clone, Debug)]
pub enum Json {
    Object(Vec<(String, Json)>),
    Array(Vec<Json>),
    Str(String),
    Int(i64),
    Double(f64),
}

/// エンコードできない値（`EncodingError.invalidValue`）
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodingFailure(pub String);

fn escape(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_value(value: &Json, indent: usize, out: &mut String) -> Result<(), EncodingFailure> {
    match value {
        Json::Str(text) => escape(text, out),
        Json::Int(number) => out.push_str(&number.to_string()),
        Json::Double(number) => {
            if !number.is_finite() {
                let name = if number.is_nan() {
                    "nan"
                } else if *number > 0.0 {
                    "inf"
                } else {
                    "-inf"
                };
                return Err(EncodingFailure(format!(
                    "Unable to encode Double.{name} directly in JSON. Use JSONEncoder.NonConformingFloatEncodingStrategy.convertToString to specify how the value should be encoded."
                )));
            }
            let text = double_description(*number);
            out.push_str(text.strip_suffix(".0").unwrap_or(&text));
        }
        Json::Array(items) => {
            out.push('[');
            if items.is_empty() {
                out.push('\n');
                out.push('\n');
                out.push_str(&"  ".repeat(indent));
            } else {
                for (position, item) in items.iter().enumerate() {
                    out.push('\n');
                    out.push_str(&"  ".repeat(indent + 1));
                    write_value(item, indent + 1, out)?;
                    if position + 1 < items.len() {
                        out.push(',');
                    }
                }
                out.push('\n');
                out.push_str(&"  ".repeat(indent));
            }
            out.push(']');
        }
        Json::Object(members) => {
            out.push('{');
            let mut sorted: Vec<&(String, Json)> = members.iter().collect();
            sorted.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            if sorted.is_empty() {
                out.push('\n');
                out.push('\n');
                out.push_str(&"  ".repeat(indent));
            } else {
                for (position, (key, item)) in sorted.iter().map(|m| (&m.0, &m.1)).enumerate() {
                    out.push('\n');
                    out.push_str(&"  ".repeat(indent + 1));
                    escape(key, out);
                    out.push_str(" : ");
                    write_value(item, indent + 1, out)?;
                    if position + 1 < sorted.len() {
                        out.push(',');
                    }
                }
                out.push('\n');
                out.push_str(&"  ".repeat(indent));
            }
            out.push('}');
        }
    }
    Ok(())
}

/// `JSONEncoder().encode(_:)`（`.prettyPrinted`, `.sortedKeys`）
///
/// # Errors
/// 有限でない `Double` があるとき。
pub fn encode(value: &Json) -> Result<String, EncodingFailure> {
    let mut out = String::new();
    write_value(value, 0, &mut out)?;
    Ok(out)
}

/// `EvaluationInputItem`
#[derive(Clone, Debug, PartialEq)]
pub struct EvaluationInputItem {
    pub query: String,
    pub answer: Vec<String>,
    pub left_context: Option<String>,
    pub right_context: Option<String>,
    pub user_dictionary: Option<Vec<InputUserDictionaryItem>>,
}

/// `InputUserDictionaryItem`（`Subcommands`）
#[derive(Clone, Debug, PartialEq)]
pub struct InputUserDictionaryItem {
    pub word: String,
    pub reading: String,
}

fn type_description(value: &serde_json::Value) -> &'static str {
    match value {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Number(_) => "number",
        serde_json::Value::String(_) => "a string",
        serde_json::Value::Array(_) => "an array",
        serde_json::Value::Object(_) => "a dictionary",
    }
}

fn path_text(path: &[String]) -> String {
    path.concat()
}

fn type_mismatch(expected: &str, found: &serde_json::Value, path: &[String]) -> String {
    format!(
        "DecodingError.typeMismatch: Expected value of type {expected}. Path: {}. Debug description: Expected to decode {expected} but found {} instead.",
        path_text(path),
        type_description(found)
    )
}

fn key_not_found(key: &str, path: &[String]) -> String {
    format!(
        "DecodingError.keyNotFound: Key '{key}' not found in keyed decoding container. Path: {}. Debug description: No value associated with key CodingKeys(stringValue: \"{key}\", intValue: nil) (\"{key}\").",
        path_text(path)
    )
}

fn child(path: &[String], segment: String) -> Vec<String> {
    let mut next = path.to_vec();
    next.push(segment);
    next
}

fn decode_string(value: &serde_json::Value, path: &[String]) -> Result<String, String> {
    match value {
        serde_json::Value::String(text) => Ok(text.clone()),
        other => Err(type_mismatch("String", other, path)),
    }
}

fn decode_string_array(value: &serde_json::Value, path: &[String]) -> Result<Vec<String>, String> {
    let serde_json::Value::Array(items) = value else {
        return Err(type_mismatch("Array<Any>", value, path));
    };
    items
        .iter()
        .enumerate()
        .map(|(index, item)| decode_string(item, &child(path, format!("[{index}]"))))
        .collect()
}

fn required<'a>(
    object: &'a serde_json::Map<String, serde_json::Value>,
    key: &str,
    path: &[String],
) -> Result<&'a serde_json::Value, String> {
    object.get(key).ok_or_else(|| key_not_found(key, path))
}

fn optional_string(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    path: &[String],
) -> Result<Option<String>, String> {
    match object.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(value) => decode_string(value, &child(path, format!(".{key}"))).map(Some),
    }
}

fn decode_user_dictionary_item(
    value: &serde_json::Value,
    path: &[String],
) -> Result<InputUserDictionaryItem, String> {
    let serde_json::Value::Object(object) = value else {
        return Err(type_mismatch("Dictionary<String, Any>", value, path));
    };
    let word = decode_string(
        required(object, "word", path)?,
        &child(path, ".word".to_owned()),
    )?;
    let reading = decode_string(
        required(object, "reading", path)?,
        &child(path, ".reading".to_owned()),
    )?;
    optional_string(object, "hint", path)?;
    Ok(InputUserDictionaryItem { word, reading })
}

fn decode_item(value: &serde_json::Value, path: &[String]) -> Result<EvaluationInputItem, String> {
    let serde_json::Value::Object(object) = value else {
        return Err(type_mismatch("Dictionary<String, Any>", value, path));
    };
    let query = decode_string(
        required(object, "query", path)?,
        &child(path, ".query".to_owned()),
    )?;
    let answer = decode_string_array(
        required(object, "answer", path)?,
        &child(path, ".answer".to_owned()),
    )?;
    decode_string_array(
        required(object, "tag", path)?,
        &child(path, ".tag".to_owned()),
    )?;
    let left_context = optional_string(object, "left_context", path)?;
    let right_context = optional_string(object, "right_context", path)?;
    let user_dictionary = match object.get("user_dictionary") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::Array(items)) => {
            let base = child(path, ".user_dictionary".to_owned());
            Some(
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        decode_user_dictionary_item(item, &child(&base, format!("[{index}]")))
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            )
        }
        Some(other) => {
            return Err(type_mismatch(
                "Array<Any>",
                other,
                &child(path, ".user_dictionary".to_owned()),
            ));
        }
    };
    Ok(EvaluationInputItem {
        query,
        answer,
        left_context,
        right_context,
        user_dictionary,
    })
}

/// `JSONDecoder().decode([EvaluationInputItem].self, from: data)`
///
/// # Errors
/// 読めないとき。メッセージは `Error: ` の後ろに出す形（`DecodingError.…`）。
pub fn decode_evaluation_items(data: &[u8]) -> Result<Vec<EvaluationInputItem>, String> {
    let bytes =
        kana_kanji_converter::file_system::decode_json_bytes(data).map_err(|_| data_corrupted())?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| data_corrupted())?;
    let serde_json::Value::Array(items) = &value else {
        return Err(type_mismatch("Array<Any>", &value, &[]));
    };
    items
        .iter()
        .enumerate()
        .map(|(index, item)| decode_item(item, &[format!("[{index}]")]))
        .collect()
}

fn data_corrupted() -> String {
    "DecodingError.dataCorrupted: Data was corrupted. Debug description: The given data was not valid JSON."
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_pretty_with_sorted_keys() {
        let value = Json::Object(vec![
            ("b".to_owned(), Json::Int(1)),
            ("a".to_owned(), Json::Array(vec![])),
            ("c".to_owned(), Json::Double(-8.0)),
        ]);
        assert_eq!(
            encode(&value).ok().as_deref(),
            Some("{\n  \"a\" : [\n\n  ],\n  \"b\" : 1,\n  \"c\" : -8\n}")
        );
    }

    #[test]
    fn escapes_slash_and_control_characters() {
        let value = Json::Str("a/b\"\u{1}".to_owned());
        assert_eq!(encode(&value).ok().as_deref(), Some("\"a\\/b\\\"\\u0001\""));
    }

    #[test]
    fn non_finite_double_is_an_error() {
        assert!(encode(&Json::Double(f64::NAN)).is_err());
    }

    #[test]
    fn decodes_items_and_reports_missing_tag() {
        let ok = br#"[{"query":"a","answer":["b"],"tag":[]}]"#;
        assert_eq!(decode_evaluation_items(ok).map(|v| v.len()), Ok(1));
        let missing = br#"[{"query":"a","answer":["b"]}]"#;
        assert!(
            decode_evaluation_items(missing)
                .is_err_and(|e| e.starts_with("DecodingError.keyNotFound: Key 'tag' not found"))
        );
    }

    #[test]
    fn invalid_json_is_data_corrupted() {
        assert!(decode_evaluation_items(b"{").is_err_and(|e| e.contains("not valid JSON")));
    }
}
