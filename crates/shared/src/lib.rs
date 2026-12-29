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

/// 利用者データのフォルダー（`%APPDATA%\KuzuKey`）。`APPDATA` が無ければ `None`。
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

/// 候補ウィンドウなどの表示。項目が無い古い設定ファイルでも読めるよう、すべて既定値を持つ。
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
#[serde(default)]
pub struct AppearanceConfig {
    /// 表示に使うフォントのファミリー名。空なら同梱の IBM Plex Sans JP。
    pub font_family: String,
    /// 候補の文字の大きさ（CSS の px）。
    pub font_size: f32,
    /// 配色。`THEMES` のどれか（`auto` は Windows の設定に従う）。
    pub theme: String,
    /// 太字にする。
    pub bold: bool,
    /// 選んでいる候補の語釈を、候補ウィンドウに出す（語釈のファイルがあるときだけ）。
    pub show_gloss: bool,
}

pub const THEMES: [&str; 8] = [
    "auto",
    "light",
    "dark",
    "onedark",
    "pastel-pink",
    "pastel-blue",
    "pastel-aurora",
    "xp",
];

/// 候補ウィンドウの 1 ページの件数。ui の番号表示と client の数字キー選択で共有する。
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
        }
    }
}

impl AppearanceConfig {
    /// 範囲外の大きさ・CSS に埋め込めない名前を、既定の値に直す。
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

/// キーテンプレートと、キーの割り当て。
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct KeyConfig {
    /// `ms-ime`・`atok`・`macos`。
    pub template: String,
    /// true のときだけ、下の 4 つのキーの割り当てを使う。
    pub custom: bool,
    /// 無変換キー。`none`・`ime-toggle`・`ime-on`・`ime-off`。
    pub muhenkan: String,
    /// 変換キー。選べる値は無変換キーと同じ。
    pub henkan: String,
    /// Ctrl + Space。`none`・`ime-toggle`。
    pub ctrl_space: String,
    /// Shift + Space。`other-width-space`・`none`・`ime-toggle`。
    pub shift_space: String,
    /// ひらがなで打つ空白の幅。`auto`（全角）・`full`・`half`。`custom` に関係なく使う。
    pub space_width: String,
    /// ひらがなで打つ数字の幅。`auto`（テンキーは半角、ほかは全角）・`full`・`half`。`custom` に関係なく使う。
    pub number_width: String,
    /// 選択した文章を言い換えるキー。`ctrl-henkan`・`ctrl-shift-space`・`none`。`custom` に関係なく使う。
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
    /// 知らない値を既定値に直す。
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
            &["ms-ime", "atok", "macos"],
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

/// 選択した文章の言い換え。オンにすると server がモデルを取得する。オフにしても取得済みのモデルは残す。
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct RewriteConfig {
    pub enable: bool,
    /// 文章を選択したとき、その上に「言い換え」ボタンを出す。
    pub selection_button: bool,
    /// 日本語の文章の翻訳先。"english"・"chinese"（簡体字）・"korean"。知らない値は英語とみなす。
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

/// 変換の動作。
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct InputConfig {
    /// true なら、入力しながら変換結果を表示する（ライブ変換）。false なら、かなのまま入力し、Space で変換する。
    pub live_conversion: bool,
    /// ローマ字立ち直り。true なら、続けて打った「w」を「っ」にせず、そのまま入力する。
    pub roman_recovery: bool,
    /// 打ち間違いの補正。true なら、ローマ字の打ち間違い（読みにアルファベットが残る入力と、全部かなになる
    /// 入力）を 1〜2 か所直した読みの変換を候補に出す。辞書の点数で確かなときは先頭に出す。
    pub typo_correction: bool,
    /// 校正支援。true なら、先頭の候補にら抜き言葉などを見つけたとき、直した候補も出す。
    pub proofreading: bool,
    /// アプリで最初に使う入力モード。"latin"（半角英数）か "kana"（ひらがな）。
    pub initial_mode: String,
    /// アプリごとの、最初の入力モード。`initial_mode` より優先する。
    pub app_modes: Vec<AppMode>,
}

/// 1 つのアプリの、最初の入力モード。
#[derive(Debug, Default, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct AppMode {
    /// exe の名前（`code.exe` など）。大文字と小文字は区別しない。
    pub app: String,
    /// "latin" か "kana"。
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

/// 変換候補の一覧に含めるもの。
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct CandidateConfig {
    /// 読みをそのまま、ひらがなで書いた候補を出す。
    pub hiragana: bool,
    /// 全角カタカナの候補を出す。
    pub katakana: bool,
    /// 半角カタカナの候補を出す。
    pub half_katakana: bool,
    /// 打ったローマ字の候補を出す。
    pub romaji: bool,
    /// 候補に使う文字の範囲。`all`・`no-ivs`・`no-surrogate`・`shift-jis`・`jis-x-0208`・`print-standard`。
    pub charset: String,
    /// 入力中に、入力の履歴と辞書の語を一覧の先頭に出す。
    pub prediction: bool,
    /// 変換候補の数字の幅。`typed`（打った幅に合わせる）・`half`（常に半角）。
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

/// 入力履歴の学習。
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct LearningConfig {
    /// true なら、確定した変換を覚えて、次からの変換に使う。
    pub enable: bool,
    /// 同じ読みで同じ語を何回確定したら覚えるか（1〜10。1 は、すぐに覚える）。
    pub threshold: u32,
    /// true なら、最初の変換と違うものを確定した入力を、誤変換を調べるための記録に残す。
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

/// 自動アップデート（launcher が行う）。
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct UpdateConfig {
    /// true なら、新しい版を自動で取得し、次のサインイン時に入れ替える。
    pub auto_update: bool,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        UpdateConfig { auto_update: true }
    }
}

/// ユーザー辞書を他の PC と同期する設定（server が同期フォルダーを読み書きする）。
/// `folder` は利用者が選んだフォルダーで、同期の置き場はその下の `KuzuKey\UserDictionary`。
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq, Default)]
#[serde(default)]
pub struct DictionarySyncConfig {
    /// true なら同期する。止めても、同期フォルダーのファイルと同期の記録は残る。
    pub enable: bool,
    pub folder: String,
    /// Google ドライブでつないでいるアカウント（画面の表示用）。
    pub drive_account: String,
    /// Google ドライブの接続の番号（つなぐたびに変える）。空でなければ Google ドライブ、空なら `folder`。
    pub drive_connection: String,
}

/// インストーラーの導入先（`%ProgramFiles%\KuzuKey`。installer/Installer.iss が固定する）。
/// 自分の exe が別の場所にある設定アプリが、同梱物を読むのに使う。
pub fn install_dir() -> Option<PathBuf> {
    // 32bit のプロセスでも 64bit の Program Files を指す
    let program_files =
        std::env::var_os("ProgramW6432").or_else(|| std::env::var_os("ProgramFiles"))?;
    Some(PathBuf::from(program_files).join("KuzuKey"))
}

/// 導入先 `base` の辞書などのフォルダー（`Dictionary`・`EmojiDictionary`・`Gloss`）。
/// 導入先では版ごとの `<name>-<版>` に入る（installer/Installer.iss）。無ければ版の付かない `<name>`
/// （開発のビルドと配置）。
pub fn bundled_dir(base: &Path, name: &str) -> PathBuf {
    let versioned = base.join(format!("{name}-{}", env!("CARGO_PKG_VERSION")));
    if versioned.is_dir() {
        versioned
    } else {
        base.join(name)
    }
}

/// 設定ファイルのパス。`APPDATA` が無ければ `None`。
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

/// 先頭の BOM（U+FEFF の UTF-8）を読み飛ばす。メモ帳などが付ける。
pub fn strip_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

/// 設定ファイルの中身を JSON として読む。BOM は読み飛ばす。壊れていれば `None`。
pub fn parse_settings_json(bytes: &[u8]) -> Option<serde_json::Value> {
    serde_json::from_slice(strip_bom(bytes)).ok()
}

/// 同じフォルダーの一時ファイルに書いてから置き換え、読む側が書き込み途中の内容を見ないようにする。
/// 失敗したときは一時ファイルを消す（直接は書かない）。
pub fn write_atomically(path: &std::path::Path, contents: &str) -> std::io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let temporary = path.with_file_name(name);
    write_via_temporary(path, &temporary, contents.as_bytes(), true, |from, to| {
        std::fs::rename(from, to)
    })
}

/// `temporary` に書いてディスクへ確定させ、閉じてから `rename` で `path` に置き換える。確定させないと、
/// 電源断で置き換えた後の中身が失われる。`sync_required` が false なら、確定の失敗を無視する
/// （クラウドやネットワークのフォルダーには、確定を受け付けないものがある）。失敗したときは一時ファイルを消す。
///
/// # Errors
/// 書けない・確定できない・置き換えられないとき。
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
    /// 設定ファイルに書く。書けないときは、理由を返す（panic しない）。
    pub fn try_write(&self) -> Result<(), String> {
        let directory = data_dir().ok_or("APPDATA が見つかりません")?;
        let config_path = directory.join(SETTINGS_FILENAME);
        let config_str = serde_json::to_string_pretty(self).map_err(|error| error.to_string())?;
        std::fs::create_dir_all(&directory)
            .and_then(|()| write_atomically(&config_path, &config_str))
            .map_err(|error| format!("{} に書き込めません（{error}）", config_path.display()))
    }

    /// 設定ファイルを読む。無ければ既定値。読めない・壊れているときは、理由を返す（panic しない）。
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

/// Zenzai の llama.cpp が前提にする CPU の命令（`llama-cpp-sys-2` が cmake に渡す既定: SSE4.2・AVX・AVX2・BMI2・FMA・F16C）。
/// 無い CPU でモデルを読むと不正命令で server が落ちるので、無いときは Zenzai を使わない。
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
        // 置き換えられない（書き込み先がフォルダー）ときは、エラーを返して一時ファイルを残さない
        let blocked = directory.join("blocked");
        std::fs::create_dir_all(blocked.join("child")).unwrap();
        assert!(write_atomically(&blocked, "x").is_err());
        assert!(!directory.join("blocked.tmp").exists());
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn bundled_folders_of_this_version_are_preferred() {
        let base = std::env::temp_dir().join(format!("kuzukey-bundled-{}", std::process::id()));
        // 版のフォルダーが無い（開発のビルド）
        assert_eq!(bundled_dir(&base, "Dictionary"), base.join("Dictionary"));
        // 別の版のフォルダーは読まない
        std::fs::create_dir_all(base.join("Dictionary-0.0.1")).unwrap();
        assert_eq!(bundled_dir(&base, "Dictionary"), base.join("Dictionary"));
        let own = base.join(format!("Dictionary-{}", env!("CARGO_PKG_VERSION")));
        std::fs::create_dir_all(&own).unwrap();
        assert_eq!(bundled_dir(&base, "Dictionary"), own);
        assert_eq!(bundled_dir(&base, "Gloss"), base.join("Gloss"));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn bom_is_skipped_when_parsing_settings() {
        let value = parse_settings_json(b"\xEF\xBB\xBF{\"a\":1}").unwrap();
        assert_eq!(value["a"], 1);
        assert!(parse_settings_json(b"nope").is_none());
    }

    fn appearance(family: &str, size: f32, theme: &str) -> AppearanceConfig {
        AppearanceConfig {
            font_family: family.into(),
            font_size: size,
            theme: theme.into(),
            bold: false,
            show_gloss: true,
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
        // Google ドライブの項目が無い、前の版の設定
        let old: DictionarySyncConfig =
            serde_json::from_str(r#"{"enable":true,"folder":"D:\\Sync"}"#).unwrap();
        assert_eq!(old.folder, r"D:\Sync");
        assert_eq!(old.drive_account, "");
        assert_eq!(old.drive_connection, "");
        assert!(!config.rewrite.enable);
        assert!(config.rewrite.selection_button);
        assert_eq!(config.rewrite.translate_to, "english");
        assert_eq!(config.keys.rewrite, "ctrl-henkan");

        // 見た目の一部だけがある場合も、残りは既定値
        let json = r#"{"version":"0.1.0","zenzai":{"enable":false,"profile":"","backend":"cpu"},"appearance":{"font_size":20}}"#;
        let config: AppConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.appearance.font_size, 20.0);
        assert_eq!(config.appearance.font_family, "");
        assert_eq!(config.appearance.theme, "auto");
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
