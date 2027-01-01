//! `%APPDATA%\KuzuKey\settings.json` のうち、server が使う項目を読む。
//!
//! 読むだけで、書き戻さない。`shared::AppConfig` は 1 項目でも読めないと全体を捨てるので使わない。

use std::path::{Path, PathBuf};

use serde_json::Value;
use shared::{proto::RewriteStyle, AppearanceConfig};

use crate::charset::Charset;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZenzaiSettings {
    pub enable: bool,
    pub profile: String,
    /// 入力履歴の学習（`learning.enable`）。設定が無いときは有効。
    pub learning: bool,
    /// 何回確定したら覚えるか（`learning.threshold`。1〜10）。設定が無いときは 1。
    pub learning_threshold: u32,
    /// 訂正の記録（`learning.record_corrections`）。設定が無いときは無効。
    pub record_corrections: bool,
    /// ライブ変換（`input.live_conversion`）。設定が無いときは有効。
    pub live_conversion: bool,
    /// ローマ字立ち直り（`input.roman_recovery`）。設定が無いときは有効。
    pub roman_recovery: bool,
    /// 打ち間違いの補正（`input.typo_correction`）。設定が無いときは有効。
    pub typo_correction: bool,
    /// 校正支援（`input.proofreading`）。設定が無いときは有効。
    pub proofreading: bool,
    /// 読みをそのまま書いた候補を、種類ごとに出すか（`candidates`）。設定が無いときはローマ字だけ出さない。
    pub hiragana: bool,
    pub katakana: bool,
    pub half_katakana: bool,
    pub romaji: bool,
    /// 候補に使う文字の範囲（`candidates.charset`）。
    pub charset: Charset,
    /// 入力中の予測候補（`candidates.prediction`）。設定が無いときは有効。
    pub prediction: bool,
    /// 変換候補の数字を、打った幅にかかわらず半角にする（`candidates.number_width` が `half`）。
    pub half_numbers: bool,
}

impl Default for ZenzaiSettings {
    fn default() -> Self {
        Self {
            enable: false,
            profile: String::new(),
            learning: true,
            learning_threshold: 1,
            record_corrections: false,
            live_conversion: true,
            roman_recovery: true,
            typo_correction: true,
            proofreading: true,
            hiragana: true,
            katakana: true,
            half_katakana: true,
            romaji: false,
            prediction: true,
            half_numbers: false,
            charset: Charset::default(),
        }
    }
}

impl ZenzaiSettings {
    /// 読めた項目だけを上書きする。欠けた項目や壊れた JSON では、今の値を保つ。
    pub fn apply_json(&mut self, json: &[u8]) {
        let value: Value = match serde_json::from_slice(shared::strip_bom(json)) {
            Ok(value) => value,
            Err(error) => {
                shared::log_error!("Failed to parse settings: {error}");
                return;
            }
        };

        let zenzai = &value["zenzai"];
        if let Some(enable) = zenzai["enable"].as_bool() {
            self.enable = enable;
        }
        if let Some(profile) = zenzai["profile"].as_str() {
            self.profile = profile.trim().to_string();
        }
        if let Some(learning) = value["learning"]["enable"].as_bool() {
            self.learning = learning;
        }
        if let Some(threshold) = value["learning"]["threshold"].as_u64() {
            self.learning_threshold = u32::try_from(threshold.clamp(1, 10)).unwrap_or(1);
        }
        if let Some(record) = value["learning"]["record_corrections"].as_bool() {
            self.record_corrections = record;
        }
        if let Some(live_conversion) = value["input"]["live_conversion"].as_bool() {
            self.live_conversion = live_conversion;
        }
        if let Some(roman_recovery) = value["input"]["roman_recovery"].as_bool() {
            self.roman_recovery = roman_recovery;
        }
        if let Some(typo_correction) = value["input"]["typo_correction"].as_bool() {
            self.typo_correction = typo_correction;
        }
        if let Some(proofreading) = value["input"]["proofreading"].as_bool() {
            self.proofreading = proofreading;
        }
        let candidates = &value["candidates"];
        for (name, item) in [
            ("hiragana", &mut self.hiragana),
            ("katakana", &mut self.katakana),
            ("half_katakana", &mut self.half_katakana),
            ("romaji", &mut self.romaji),
            ("prediction", &mut self.prediction),
        ] {
            if let Some(show) = candidates[name].as_bool() {
                *item = show;
            }
        }
        if let Some(charset) = candidates["charset"].as_str().and_then(Charset::parse) {
            self.charset = charset;
        }
        match candidates["number_width"].as_str() {
            Some("half") => self.half_numbers = true,
            Some("typed") => self.half_numbers = false,
            _ => {}
        }
    }

    /// ファイルがあるのに読めなかったときは `false`（今の値を保つ。後で読み直す）。
    pub fn load(&mut self, path: &Path) -> bool {
        match std::fs::read(path) {
            Ok(json) => self.apply_json(&json),
            Err(error) => {
                shared::log_error!("Failed to read settings: {error}");
                return error.kind() == std::io::ErrorKind::NotFound;
            }
        }
        true
    }
}

/// client が使う設定。
#[derive(Debug, PartialEq, Eq)]
pub struct ClientSettings {
    pub live_conversion: bool,
    /// `keys` の JSON
    pub keys_json: String,
    /// このアプリの最初の入力モードが「ひらがな」
    pub start_in_kana: bool,
    /// 文章を選択したとき「言い換え」ボタンを出す（言い換えが使えるかは含まない）
    pub rewrite_button: bool,
    /// 日本語の文章の翻訳先（`rewrite.translate_to`）。無い・知らない値は英語
    pub translate_to: RewriteStyle,
    /// 「外観」のテーマ・フォントの名前と太字。候補ウィンドウと同じ読み方をする
    pub theme: String,
    pub font_family: String,
    pub bold: bool,
}

impl Default for ClientSettings {
    fn default() -> Self {
        let appearance = AppearanceConfig::default();
        Self {
            live_conversion: true,
            keys_json: String::new(),
            start_in_kana: false,
            rewrite_button: true,
            translate_to: RewriteStyle::English,
            theme: appearance.theme,
            font_family: appearance.font_family,
            bold: appearance.bold,
        }
    }
}

/// `app`（exe の名前）で読み込まれた client が使う設定。ファイルが無い・壊れているときは既定値。
///
/// # Errors
/// ファイルがあるのに読めないとき。既定値を返すと client がそれを使い続けるので、尋ね直させる。
pub fn client_settings(path: Option<&Path>, app: &str) -> std::io::Result<ClientSettings> {
    let Some(path) = path else {
        return Ok(ClientSettings::default());
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ClientSettings::default())
        }
        Err(error) => return Err(error),
    };
    let Some(value) = shared::parse_settings_json(&bytes) else {
        return Ok(ClientSettings::default());
    };
    let input = &value["input"];
    let app = app.to_lowercase();
    let mode = input["app_modes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|rule| {
            rule["app"]
                .as_str()
                .is_some_and(|name| !app.is_empty() && name.to_lowercase() == app)
        })
        .map_or(&input["initial_mode"], |rule| &rule["mode"]);
    let appearance = serde_json::from_value::<AppearanceConfig>(value["appearance"].clone())
        .unwrap_or_default()
        .sanitized();
    Ok(ClientSettings {
        live_conversion: input["live_conversion"].as_bool().unwrap_or(true),
        keys_json: value.get("keys").map(Value::to_string).unwrap_or_default(),
        start_in_kana: mode.as_str() == Some("kana"),
        rewrite_button: value["rewrite"]["selection_button"]
            .as_bool()
            .unwrap_or(true),
        translate_to: match value["rewrite"]["translate_to"].as_str() {
            Some("chinese") => RewriteStyle::Chinese,
            Some("korean") => RewriteStyle::Korean,
            _ => RewriteStyle::English,
        },
        theme: appearance.theme,
        font_family: appearance.font_family,
        bold: appearance.bold,
    })
}

/// ユーザー辞書の同期の設定（`dictionary_sync`）。項目ごとに読み、無い項目・型が違う項目は無効（既定）にする。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DictionarySyncSettings {
    pub enable: bool,
    /// 利用者が選んだフォルダー（`KuzuKey\UserDictionary` を付ける前）。
    pub folder: String,
    /// Google ドライブの接続の番号。空でなければ Google ドライブ、空なら `folder`。
    pub drive_connection: String,
}

/// ファイルが無い・壊れているときは無効（既定）。ファイルがあるのに読めないときは `None`（今の状態を変えない）。
pub fn dictionary_sync_settings(path: Option<&Path>) -> Option<DictionarySyncSettings> {
    let Some(path) = path else {
        return Some(DictionarySyncSettings::default());
    };
    match std::fs::read(path) {
        Ok(bytes) => Some(dictionary_sync_settings_from(&bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Some(DictionarySyncSettings::default())
        }
        Err(_) => None,
    }
}

fn dictionary_sync_settings_from(bytes: &[u8]) -> DictionarySyncSettings {
    let Some(value) = shared::parse_settings_json(bytes) else {
        return DictionarySyncSettings::default();
    };
    let section = &value["dictionary_sync"];
    DictionarySyncSettings {
        enable: section["enable"].as_bool().unwrap_or(false),
        folder: section["folder"].as_str().unwrap_or_default().to_string(),
        drive_connection: section["drive_connection"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
    }
}

/// 言い換えがオンか（`rewrite.enable`）。読み方は `enabled`。
pub fn rewrite_enabled(path: Option<&Path>) -> Option<bool> {
    enabled(path, "rewrite")
}

/// ニューラル変換が有効か（`zenzai.enable`）。読み方は `enabled`。
pub fn neural_enabled(path: Option<&Path>) -> Option<bool> {
    enabled(path, "zenzai")
}

/// `section` の `enable`。ファイルや項目が無い・型が違う・壊れているときはオフ。
/// ファイルがあるのに読めないときは `None`（今の状態を変えない）。
fn enabled(path: Option<&Path>, section: &str) -> Option<bool> {
    let Some(path) = path else {
        return Some(false);
    };
    match std::fs::read(path) {
        Ok(bytes) => Some(
            shared::parse_settings_json(&bytes)
                .and_then(|value| value[section]["enable"].as_bool())
                .unwrap_or(false),
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

pub fn default_settings_path() -> Option<PathBuf> {
    shared::settings_path()
}

/// 入力の履歴の場所（`%LOCALAPPDATA%\KuzuKey\history.json`）。
pub fn default_history_path() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|local| PathBuf::from(local).join("KuzuKey").join("history.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_settings_file_that_cannot_be_read_is_not_taken_as_sync_off() {
        use std::os::windows::fs::OpenOptionsExt as _;

        let directory =
            std::env::temp_dir().join(format!("kuzukey-sync-settings-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("settings.json");
        std::fs::write(&path, r#"{"dictionary_sync":{"enable":true,"folder":"x"}}"#).unwrap();
        assert_eq!(dictionary_sync_settings(Some(&path)).unwrap().folder, "x");
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert_eq!(dictionary_sync_settings(Some(&path)), None);
        drop(held);
        std::fs::remove_file(&path).unwrap();
        let off = Some(DictionarySyncSettings::default());
        assert_eq!(dictionary_sync_settings(Some(&path)), off);
        assert_eq!(dictionary_sync_settings(None), off);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    fn current() -> ZenzaiSettings {
        ZenzaiSettings {
            enable: true,
            profile: "前の値".to_string(),
            learning: false,
            learning_threshold: 3,
            roman_recovery: false,
            typo_correction: true,
            proofreading: false,
            ..ZenzaiSettings::default()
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
            learning: false,
            learning_threshold: 3,
            roman_recovery: false,
            typo_correction: true,
            proofreading: false,
            ..ZenzaiSettings::default()
        };
        assert_eq!(applied(json), expected);
        assert_eq!(applied(&format!("\u{FEFF}{json}")), expected);
    }

    #[test]
    fn dictionary_sync_is_off_unless_the_items_are_readable() {
        let on = DictionarySyncSettings {
            enable: true,
            folder: r"D:\Sync".to_string(),
            drive_connection: String::new(),
        };
        assert_eq!(
            dictionary_sync_settings_from(
                br#"{"dictionary_sync":{"enable":true,"drive_connection":"c"}}"#
            )
            .drive_connection,
            "c"
        );
        let json = r#"{"dictionary_sync":{"enable":true,"folder":"D:\\Sync"}}"#;
        assert_eq!(dictionary_sync_settings_from(json.as_bytes()), on);
        assert_eq!(
            dictionary_sync_settings_from(format!("\u{FEFF}{json}").as_bytes()),
            on
        );
        for json in [
            r#"{"version":"0.1.0"}"#,
            r#"{"dictionary_sync":{"enable":"yes","folder":3}}"#,
            r#"{"dictionary_sync":null}"#,
            "broken",
        ] {
            assert_eq!(
                dictionary_sync_settings_from(json.as_bytes()),
                DictionarySyncSettings::default(),
                "{json}"
            );
        }
        let partial =
            dictionary_sync_settings_from(br#"{"dictionary_sync":{"enable":true,"folder":5}}"#);
        assert!(partial.enable);
        assert_eq!(partial.folder, "");
    }

    #[test]
    fn reads_the_switches() {
        type Switch = fn(&ZenzaiSettings) -> bool;
        let switches: [(&str, &str, Switch); 6] = [
            ("learning", "enable", |s| s.learning),
            ("learning", "record_corrections", |s| s.record_corrections),
            ("input", "live_conversion", |s| s.live_conversion),
            ("input", "roman_recovery", |s| s.roman_recovery),
            ("input", "typo_correction", |s| s.typo_correction),
            ("input", "proofreading", |s| s.proofreading),
        ];
        for (section, name, read) in switches {
            let mut settings = current();
            for value in [true, false] {
                let json = format!(r#"{{"{section}":{{"{name}":{value}}}}}"#);
                settings.apply_json(json.as_bytes());
                assert_eq!(read(&settings), value, "{json}");
            }
        }
        assert_eq!(
            applied(r#"{"learning":{"threshold":99}}"#).learning_threshold,
            10
        );
        let default = ZenzaiSettings::default();
        assert!(default.learning && default.roman_recovery && default.proofreading);
    }

    #[test]
    fn reads_candidate_items() {
        let mut settings = ZenzaiSettings::default();
        let kinds = |s: &ZenzaiSettings| (s.hiragana, s.katakana, s.half_katakana, s.romaji);
        assert_eq!(kinds(&settings), (true, true, true, false));
        assert_eq!(settings.charset, Charset::NoIvs);
        settings.apply_json(
            br#"{"candidates":{"hiragana":false,"half_katakana":false,"romaji":true,"charset":"shift-jis"}}"#,
        );
        assert_eq!(kinds(&settings), (false, true, false, true));
        assert_eq!(settings.charset, Charset::ShiftJis);
        settings.apply_json(br#"{"candidates":{"katakana":false,"charset":"x"}}"#);
        assert_eq!(kinds(&settings), (false, false, false, true));
        assert_eq!(settings.charset, Charset::ShiftJis);
    }

    #[test]
    fn reads_candidate_number_width() {
        let mut settings = ZenzaiSettings::default();
        assert!(!settings.half_numbers);
        settings.apply_json(br#"{"candidates":{"number_width":"half"}}"#);
        assert!(settings.half_numbers);
        settings.apply_json(br#"{"candidates":{"number_width":"x"}}"#);
        assert!(settings.half_numbers);
        settings.apply_json(br#"{"candidates":{"number_width":"typed"}}"#);
        assert!(!settings.half_numbers);
    }

    #[test]
    fn keeps_current_values_for_unreadable_items_and_broken_json() {
        for json in [
            "{}",
            r#"{"zenzai":{}}"#,
            r#"{"zenzai":null}"#,
            r#"{"zenzai":{"enable":"no","profile":1},"learning":{"enable":"yes"}}"#,
            "[]",
            "",
            "{",
            r#"{"zenzai":{"enable":false,"#,
        ] {
            assert_eq!(applied(json), current(), "{json}");
        }
    }

    #[test]
    fn client_settings_are_an_error_only_when_the_file_cannot_be_read() {
        let directory =
            std::env::temp_dir().join(format!("kuzukey-client-settings-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("settings.json");
        let defaults = ClientSettings::default();
        assert_eq!(client_settings(Some(&path), "").unwrap(), defaults);
        std::fs::write(&path, "{").unwrap();
        assert_eq!(client_settings(Some(&path), "").unwrap(), defaults);
        std::fs::write(
            &path,
            r#"{"appearance":{"theme":"xp","font_family":"Meiryo","bold":true},"rewrite":{"translate_to":"korean"}}"#,
        )
        .unwrap();
        let settings = client_settings(Some(&path), "").unwrap();
        assert_eq!(settings.theme, "xp");
        assert_eq!(settings.translate_to, RewriteStyle::Korean);
        assert_eq!(
            (settings.font_family.as_str(), settings.bold),
            ("Meiryo", true)
        );
        use std::os::windows::fs::OpenOptionsExt as _;
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(client_settings(Some(&path), "").is_err());
        drop(held);
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
