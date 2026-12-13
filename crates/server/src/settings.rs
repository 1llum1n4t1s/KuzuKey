//! `%APPDATA%\Kuzukey\settings.json` のうち、server が使う項目を読む。
//!
//! 読むだけで、書き戻さない。`shared::AppConfig` はファイルを書き戻し、壊れた内容で panic するので使わない。

use std::path::{Path, PathBuf};

use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZenzaiSettings {
    pub enable: bool,
    pub profile: String,
}

impl ZenzaiSettings {
    /// 読めた項目だけを上書きする。欠けた項目や壊れた JSON では、今の値を保つ。
    pub fn apply_json(&mut self, json: &[u8]) {
        let json = json.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(json);
        let value: Value = match serde_json::from_slice(json) {
            Ok(value) => value,
            Err(error) => {
                eprintln!("Failed to parse settings: {error}");
                return;
            }
        };

        let zenzai = &value["zenzai"];
        if let Some(enable) = zenzai["enable"].as_bool() {
            self.enable = enable;
        }
        if let Some(profile) = zenzai["profile"].as_str() {
            self.profile = profile.to_string();
        }
    }

    pub fn load(&mut self, path: &Path) {
        match std::fs::read(path) {
            Ok(json) => self.apply_json(&json),
            Err(error) => eprintln!("Failed to read settings: {error}"),
        }
    }
}

pub fn default_settings_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("Kuzukey").join("settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn current() -> ZenzaiSettings {
        ZenzaiSettings {
            enable: true,
            profile: "前の値".to_string(),
        }
    }

    fn applied(json: &str) -> ZenzaiSettings {
        let mut settings = current();
        settings.apply_json(json.as_bytes());
        settings
    }

    #[test]
    fn reads_zenzai_items_with_or_without_bom() {
        let json =
            r#"{"version":"0.1.0","zenzai":{"enable":false,"profile":"技術者","backend":"cpu"}}"#;
        let expected = ZenzaiSettings {
            enable: false,
            profile: "技術者".to_string(),
        };
        assert_eq!(applied(json), expected);
        assert_eq!(applied(&format!("\u{FEFF}{json}")), expected);
    }

    #[test]
    fn keeps_current_values_for_missing_or_mistyped_items() {
        for json in [
            "{}",
            r#"{"zenzai":{}}"#,
            r#"{"zenzai":null}"#,
            r#"{"zenzai":{"enable":"no","profile":1}}"#,
            "[]",
        ] {
            assert_eq!(applied(json), current(), "{json}");
        }
    }

    #[test]
    fn keeps_current_values_for_broken_json() {
        for json in ["", "{", r#"{"zenzai":{"enable":false,"#] {
            assert_eq!(applied(json), current(), "{json}");
        }
    }
}
