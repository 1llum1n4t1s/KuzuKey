use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[allow(clippy::result_large_err)]
pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/kuzukey.rs"));
    include!(concat!(env!("OUT_DIR"), "/window.rs"));
}

pub mod forget_note;
pub mod instance;
pub mod log;
pub mod pipe;
pub mod priority;
pub mod rewrite_text;
pub mod user_dictionary;

pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|appdata| PathBuf::from(appdata).join("KuzuKey"))
}

const SETTINGS_FILENAME: &str = "settings.json";

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ZenzaiConfig {
    pub enable: bool,
    pub profile: String,
    pub backend: String,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
#[serde(default)]
pub struct AppearanceConfig {
    pub font_family: String,
    pub font_size: f32,
    pub theme: String,
    pub bold: bool,
    pub show_gloss: bool,
    pub liquid_glass: bool,
}

pub const THEMES: [&str; 10] = [
    "auto",
    "light",
    "dark",
    "onedark",
    "claude-code-dark",
    "claude-code-light",
    "pastel-pink",
    "pastel-blue",
    "pastel-aurora",
    "xp",
];

pub const CANDIDATE_PAGE_SIZE: usize = 5;

pub const DEFAULT_FONT_SIZE: f32 = 14.0;
pub const MIN_FONT_SIZE: f32 = 8.0;
pub const MAX_FONT_SIZE: f32 = 48.0;

impl Default for AppearanceConfig {
    fn default() -> Self {
        AppearanceConfig {
            font_family: String::new(),
            font_size: DEFAULT_FONT_SIZE,
            theme: "auto".to_string(),
            bold: false,
            show_gloss: true,
            liquid_glass: false,
        }
    }
}

impl AppearanceConfig {
    pub fn sanitized(mut self) -> Self {
        if !self.font_size.is_finite() {
            self.font_size = DEFAULT_FONT_SIZE;
        }
        self.font_size = self.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        let name = self.font_family.trim();
        let usable = name.chars().count() <= 100
            && !name.chars().any(|c| {
                c.is_control() || matches!(c, '"' | '\\' | '\'' | '<' | '>' | ';' | '{' | '}')
            });
        self.font_family = if usable {
            name.to_string()
        } else {
            String::new()
        };
        if !THEMES.contains(&self.theme.as_str()) {
            self.theme = "auto".to_string();
        }
        self
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct KeyConfig {
    pub template: String,
    pub custom: bool,
    pub muhenkan: String,
    pub henkan: String,
    pub ctrl_space: String,
    pub shift_space: String,
    pub space_width: String,
    pub number_width: String,
    pub rewrite: String,
}

impl Default for KeyConfig {
    fn default() -> Self {
        KeyConfig {
            template: "ms-ime".to_string(),
            custom: false,
            muhenkan: "ime-off".to_string(),
            henkan: "ime-on".to_string(),
            ctrl_space: "none".to_string(),
            shift_space: "other-width-space".to_string(),
            space_width: "auto".to_string(),
            number_width: "auto".to_string(),
            rewrite: "ctrl-henkan".to_string(),
        }
    }
}

impl KeyConfig {
    pub fn sanitized(mut self) -> Self {
        const ON_OFF: &[&str] = &["none", "ime-toggle", "ime-on", "ime-off"];
        let default = KeyConfig::default();
        let keep = |value: &mut String, allowed: &[&str], fallback: &str| {
            if !allowed.contains(&value.as_str()) {
                *value = fallback.to_string();
            }
        };
        keep(
            &mut self.template,
            &["ms-ime", "atok", "macos", "mozc"],
            &default.template,
        );
        keep(&mut self.muhenkan, ON_OFF, &default.muhenkan);
        keep(&mut self.henkan, ON_OFF, &default.henkan);
        keep(
            &mut self.ctrl_space,
            &["none", "ime-toggle"],
            &default.ctrl_space,
        );
        keep(
            &mut self.shift_space,
            &["other-width-space", "none", "ime-toggle"],
            &default.shift_space,
        );
        const WIDTHS: &[&str] = &["auto", "full", "half"];
        keep(&mut self.space_width, WIDTHS, &default.space_width);
        keep(&mut self.number_width, WIDTHS, &default.number_width);
        keep(
            &mut self.rewrite,
            &["ctrl-henkan", "ctrl-shift-space", "none"],
            &default.rewrite,
        );
        self
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct RewriteConfig {
    pub enable: bool,
    pub selection_button: bool,
    pub translate_to: String,
}

impl Default for RewriteConfig {
    fn default() -> Self {
        RewriteConfig {
            enable: false,
            selection_button: true,
            translate_to: "english".to_string(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct InputConfig {
    pub live_conversion: bool,
    pub roman_recovery: bool,
    pub typo_correction: bool,
    pub proofreading: bool,
    pub initial_mode: String,
    pub app_modes: Vec<AppMode>,
}

#[derive(Debug, Default, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct AppMode {
    pub app: String,
    pub mode: String,
}

impl Default for InputConfig {
    fn default() -> Self {
        InputConfig {
            live_conversion: true,
            roman_recovery: true,
            typo_correction: true,
            proofreading: true,
            initial_mode: "latin".to_string(),
            app_modes: Vec::new(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct CandidateConfig {
    pub hiragana: bool,
    pub katakana: bool,
    pub half_katakana: bool,
    pub romaji: bool,
    pub charset: String,
    pub prediction: bool,
    pub number_width: String,
}

impl Default for CandidateConfig {
    fn default() -> Self {
        CandidateConfig {
            hiragana: true,
            katakana: true,
            half_katakana: true,
            romaji: false,
            charset: "no-ivs".to_string(),
            prediction: true,
            number_width: "typed".to_string(),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct LearningConfig {
    pub enable: bool,
    pub threshold: u32,
    pub record_corrections: bool,
}

impl Default for LearningConfig {
    fn default() -> Self {
        LearningConfig {
            enable: true,
            threshold: 1,
            record_corrections: false,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct UpdateConfig {
    pub auto_update: bool,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        UpdateConfig { auto_update: true }
    }
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct DictionarySyncConfig {
    pub enable: bool,
    pub folder: String,
    pub drive_account: String,
    pub drive_connection: String,
}

pub fn install_dir() -> Option<PathBuf> {
    let program_files =
        std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles"))?;
    Some(PathBuf::from(program_files).join("KuzuKey"))
}

pub fn bundled_dir(base: &Path, name: &str) -> PathBuf {
    let versioned = base.join(format!("{name}-{}", env!("CARGO_PKG_VERSION")));
    if versioned.is_dir() {
        versioned
    } else {
        base.join(name)
    }
}

pub fn settings_path() -> Option<PathBuf> {
    data_dir().map(|directory| directory.join(SETTINGS_FILENAME))
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct AppConfig {
    pub version: String,
    pub zenzai: ZenzaiConfig,
    #[serde(default)]
    pub appearance: AppearanceConfig,
    #[serde(default)]
    pub keys: KeyConfig,
    #[serde(default)]
    pub input: InputConfig,
    #[serde(default)]
    pub candidates: CandidateConfig,
    #[serde(default)]
    pub learning: LearningConfig,
    #[serde(default)]
    pub update: UpdateConfig,
    #[serde(default)]
    pub dictionary_sync: DictionarySyncConfig,
    #[serde(default)]
    pub rewrite: RewriteConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        AppConfig {
            version: "0.1.0".to_string(),
            zenzai: ZenzaiConfig {
                enable: false,
                profile: "".to_string(),
                backend: "cpu".to_string(),
            },
            appearance: AppearanceConfig::default(),
            keys: KeyConfig::default(),
            input: InputConfig::default(),
            candidates: CandidateConfig::default(),
            learning: LearningConfig::default(),
            update: UpdateConfig::default(),
            dictionary_sync: DictionarySyncConfig::default(),
            rewrite: RewriteConfig::default(),
        }
    }
}

pub fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

pub fn parse_settings_json(bytes: &[u8]) -> Option<serde_json::Value> {
    serde_json::from_slice(strip_bom(bytes)).ok()
}

pub fn write_atomically(path: &std::path::Path, contents: &str) -> std::io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let temporary = path.with_file_name(name);
    write_via_temporary(path, &temporary, contents.as_bytes(), true, |from, to| {
        std::fs::rename(from, to)
    })
}

pub fn write_via_temporary(
    path: &std::path::Path,
    temporary: &std::path::Path,
    bytes: &[u8],
    sync_required: bool,
    rename: impl FnOnce(&std::path::Path, &std::path::Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use std::io::Write as _;

    let written = std::fs::File::create(temporary).and_then(|mut file| {
        file.write_all(bytes)?;
        let synced = file.sync_all();
        if sync_required {
            synced?;
        }
        Ok(())
    });
    let result = written.and_then(|()| rename(temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

impl AppConfig {
    pub fn try_write(&self) -> Result<(), String> {
        let directory = data_dir().ok_or("APPDATA が見つかりません")?;
        let config_path = directory.join(SETTINGS_FILENAME);
        let config_str = serde_json::to_string_pretty(self).map_err(|error| error.to_string())?;
        std::fs::create_dir_all(&directory)
            .and_then(|()| write_atomically(&config_path, &config_str))
            .map_err(|error| format!("{} に書き込めません（{error}）", config_path.display()))
    }

    pub fn try_read() -> Result<Self, String> {
        let Some(config_path) = settings_path() else {
            return Ok(AppConfig::default());
        };
        let config_str = match std::fs::read_to_string(&config_path) {
            Ok(config_str) => config_str,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(AppConfig::default())
            }
            Err(error) => return Err(format!("{} を読めません（{error}）", config_path.display())),
        };
        serde_json::from_slice(strip_bom(config_str.as_bytes())).map_err(|error| {
            format!(
                "{} の内容が壊れています（{error}）。ファイルを直すか、削除して既定の設定に戻してください",
                config_path.display()
            )
        })
    }
}

pub fn supports_liquid_glass() -> bool {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;

    const WINDOWS_11: u32 = 22000;
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    unsafe { RtlGetVersion(&mut info) == 0 && info.dwBuildNumber >= WINDOWS_11 }
}

pub fn cpu_supports_zenzai() -> bool {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        std::is_x86_feature_detected!("sse4.2")
            && std::is_x86_feature_detected!("avx")
            && std::is_x86_feature_detected!("avx2")
            && std::is_x86_feature_detected!("bmi2")
            && std::is_x86_feature_detected!("fma")
            && std::is_x86_feature_detected!("f16c")
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_replaces_the_file_and_leaves_no_temporary() {
        let directory = std::env::temp_dir().join(format!("kuzukey-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("settings.json");
        write_atomically(&path, "old").unwrap();
        write_atomically(&path, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        assert!(!directory.join("settings.json.tmp").exists());
        let blocked = directory.join("blocked");
        std::fs::create_dir_all(blocked.join("child")).unwrap();
        assert!(write_atomically(&blocked, "x").is_err());
        assert!(!directory.join("blocked.tmp").exists());
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn bundled_folders_of_this_version_are_preferred() {
        let base = std::env::temp_dir().join(format!("kuzukey-bundled-{}", std::process::id()));
        assert_eq!(bundled_dir(&base, "Dictionary"), base.join("Dictionary"));
        std::fs::create_dir_all(base.join("Dictionary-0.0.1")).unwrap();
        assert_eq!(bundled_dir(&base, "Dictionary"), base.join("Dictionary"));
        let own = base.join(format!("Dictionary-{}", env!("CARGO_PKG_VERSION")));
        std::fs::create_dir_all(&own).unwrap();
        assert_eq!(bundled_dir(&base, "Dictionary"), own);
        assert_eq!(bundled_dir(&base, "Gloss"), base.join("Gloss"));
        std::fs::remove_dir_all(&base).unwrap();
    }

    fn appearance(family: &str, size: f32, theme: &str) -> AppearanceConfig {
        AppearanceConfig {
            font_family: family.into(),
            font_size: size,
            theme: theme.into(),
            bold: false,
            show_gloss: true,
            liquid_glass: false,
        }
    }

    #[test]
    fn old_settings_without_appearance_still_load() {
        let json = r#"{"version":"0.1.0","zenzai":{"enable":true,"profile":"p","backend":"cpu"}}"#;
        let config: AppConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.appearance, AppearanceConfig::default());
        assert_eq!(config.appearance.theme, "auto");
        assert_eq!(config.keys, KeyConfig::default());
        assert_eq!(config.input, InputConfig::default());
        assert!(config.input.live_conversion);
        assert_eq!(config.candidates, CandidateConfig::default());
        assert!(config.learning.enable);
        assert!(config.update.auto_update);
        assert!(config.zenzai.enable);
        assert_eq!(config.dictionary_sync, DictionarySyncConfig::default());
        assert!(!config.dictionary_sync.enable);
        assert_eq!(config.dictionary_sync.folder, "");
        let old: DictionarySyncConfig =
            serde_json::from_str(r#"{"enable":true,"folder":"D:\\Sync"}"#).unwrap();
        assert_eq!(old.folder, r"D:\Sync");
        assert_eq!(old.drive_account, "");
        assert_eq!(old.drive_connection, "");
        assert!(!config.rewrite.enable);
        assert!(config.rewrite.selection_button);
        assert_eq!(config.rewrite.translate_to, "english");
        assert_eq!(config.keys.rewrite, "ctrl-henkan");

        let json = r#"{"version":"0.1.0","zenzai":{"enable":false,"profile":"","backend":"cpu"},"appearance":{"font_size":20}}"#;
        let config: AppConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.appearance.font_size, 20.0);
        assert_eq!(config.appearance.font_family, "");
        assert_eq!(config.appearance.theme, "auto");
        assert!(!config.appearance.liquid_glass);
    }

    #[test]
    fn sanitized_clamps_size_and_drops_unsafe_names() {
        let big = appearance(" Yu Gothic UI ", 999.0, "dark").sanitized();
        assert_eq!(big.font_size, MAX_FONT_SIZE);
        assert_eq!(big.font_family, "Yu Gothic UI");
        assert_eq!(big.theme, "dark");
        let small = appearance("", 1.0, "light").sanitized();
        assert_eq!(small.font_size, MIN_FONT_SIZE);
        assert_eq!(small.theme, "light");
        let nan = appearance("", f32::NAN, "sepia").sanitized();
        assert_eq!(nan.font_size, DEFAULT_FONT_SIZE);
        assert_eq!(nan.theme, "auto");
        for bad in ["a\"b", "a\\b", "x;y", "<b>", "a\nb"] {
            assert_eq!(
                appearance(bad, 14.0, "auto").sanitized().font_family,
                "",
                "{bad:?}"
            );
        }
    }

    #[test]
    fn key_config_replaces_unknown_values_with_defaults() {
        let json =
            r#"{"template":"vje","custom":true,"muhenkan":"ime-toggle","ctrl_space":"ime-on"}"#;
        let keys: KeyConfig = serde_json::from_str(json).unwrap();
        let keys = keys.sanitized();
        assert_eq!(keys.template, "ms-ime");
        assert!(keys.custom);
        assert_eq!(keys.muhenkan, "ime-toggle");
        assert_eq!(keys.henkan, "ime-on");
        assert_eq!(keys.ctrl_space, "none");
    }
}
