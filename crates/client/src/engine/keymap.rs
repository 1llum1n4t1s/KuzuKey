//! キーテンプレートと、キーの割り当て（`%APPDATA%\KuzuKey\settings.json` の `keys`）。
//!
//! この DLL は全アプリに読み込まれるので、設定は読むだけで、読めなければ既定値にする
//! （`shared::AppConfig` はファイルを書き戻し、壊れた内容で panic するので使わない）。
//! AppContainer のアプリ（ストアアプリ、Windows の検索など）はこのファイルを読めないので、既定値になる。

use std::path::PathBuf;

use shared::KeyConfig;

use super::user_action::{Function, UserAction};

const VK_SPACE: usize = 0x20;
const VK_CONVERT: usize = 0x1C;
const VK_NONCONVERT: usize = 0x1D;
const VK_OEM_AT: usize = 0xC0; // 日本語キーボードの @
const VK_OEM_OPEN_BRACKET: usize = 0xDB; // 日本語キーボードの [

/// 通常のキー解釈より先に決める動き。
#[derive(Debug, PartialEq)]
pub enum Mapped {
    Action(UserAction),
    ImeOn,
    ImeOff,
    /// 別幅スペース。普段のスペースは半角なので、全角の空白を入れる。
    WideSpace,
}

#[derive(Debug, Clone, Copy)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

pub fn load() -> KeyConfig {
    std::env::var_os("APPDATA")
        .map(|appdata| PathBuf::from(appdata).join("KuzuKey").join("settings.json"))
        .and_then(|path| std::fs::read(path).ok())
        .map_or_else(KeyConfig::default, |bytes| parse(&bytes))
}

/// server から受け取った `keys` の JSON（空なら既定値）。
pub fn parse_keys_json(json: &str) -> KeyConfig {
    serde_json::from_str::<KeyConfig>(json)
        .unwrap_or_default()
        .sanitized()
}

fn parse(bytes: &[u8]) -> KeyConfig {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    serde_json::from_slice::<serde_json::Value>(bytes)
        .ok()
        .and_then(|value| value.get("keys").cloned())
        .and_then(|keys| serde_json::from_value::<KeyConfig>(keys).ok())
        .unwrap_or_default()
        .sanitized()
}

/// 設定を読む必要があるキーかどうか。それ以外のキーではファイルを開かない
/// （入力中でない Ctrl+C などは、全アプリで毎回通るので読まない）。
pub fn is_configurable(key: usize, modifiers: Modifiers, composing: bool) -> bool {
    matches!(key, VK_CONVERT | VK_NONCONVERT)
        || (key == VK_SPACE && (modifiers.ctrl || modifiers.shift))
        || (composing && modifiers.ctrl && !modifiers.alt && !modifiers.shift)
}

/// `composing` は入力中・変換中、`kana` は IME がオン。None なら通常の解釈に任せる。
pub fn map(
    config: &KeyConfig,
    key: usize,
    modifiers: Modifiers,
    composing: bool,
    kana: bool,
) -> Option<Mapped> {
    let Modifiers { ctrl, shift, alt } = modifiers;
    if alt {
        return None;
    }

    if config.custom {
        let assigned = match (key, ctrl, shift) {
            (VK_NONCONVERT, false, false) => Some(&config.muhenkan),
            (VK_CONVERT, false, false) => Some(&config.henkan),
            (VK_SPACE, true, false) => Some(&config.ctrl_space),
            (VK_SPACE, false, true) => Some(&config.shift_space),
            _ => None,
        };
        match assigned.map(String::as_str) {
            Some("ime-toggle") => return Some(Mapped::Action(UserAction::ToggleInputMode)),
            Some("ime-off") => return Some(Mapped::ImeOff),
            // 入力中の IME-オンは何もしないので、テンプレートの動きに任せる
            Some("ime-on") if !composing => return Some(Mapped::ImeOn),
            Some("other-width-space") if !composing && kana => return Some(Mapped::WideSpace),
            _ => {}
        }
    }

    if !composing || shift {
        return None;
    }
    if !ctrl {
        // 入力中の変換キーは次の候補
        return (key == VK_CONVERT).then_some(Mapped::Action(UserAction::Space));
    }

    let atok = config.template == "atok";
    let action = match key {
        0x55 => UserAction::Function(Function::Six), // Ctrl+U: ひらがな
        0x49 => UserAction::Function(Function::Seven), // Ctrl+I: 全角カタカナ
        0x4F => UserAction::Function(Function::Eight), // Ctrl+O: 半角カタカナ
        0x50 => UserAction::Function(Function::Nine), // Ctrl+P: 全角英数
        0x54 if !atok => UserAction::Function(Function::Ten), // Ctrl+T: 半角英数
        VK_OEM_AT if atok => UserAction::Function(Function::Ten), // Ctrl+@: 半角英数
        0x4D | 0x4E if atok => UserAction::Enter,    // Ctrl+M・Ctrl+N: 確定
        0x48 if atok => UserAction::Backspace,       // Ctrl+H: 前の文字を削除
        VK_OEM_OPEN_BRACKET if atok => UserAction::Escape, // Ctrl+[: 全文字削除
        _ => return None,
    };
    Some(Mapped::Action(action))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Modifiers = Modifiers {
        ctrl: false,
        shift: false,
        alt: false,
    };
    const CTRL: Modifiers = Modifiers {
        ctrl: true,
        shift: false,
        alt: false,
    };
    const SHIFT: Modifiers = Modifiers {
        ctrl: false,
        shift: true,
        alt: false,
    };

    fn custom() -> KeyConfig {
        KeyConfig {
            custom: true,
            ..KeyConfig::default()
        }
    }

    #[test]
    fn assignments_apply_only_when_custom_is_on() {
        let off = KeyConfig::default();
        assert_eq!(map(&off, VK_NONCONVERT, PLAIN, false, true), None);
        assert_eq!(map(&off, VK_SPACE, SHIFT, false, true), None);
        let on = custom();
        assert_eq!(
            map(&on, VK_NONCONVERT, PLAIN, false, true),
            Some(Mapped::ImeOff)
        );
        assert_eq!(
            map(&on, VK_CONVERT, PLAIN, false, false),
            Some(Mapped::ImeOn)
        );
        assert_eq!(
            map(&on, VK_SPACE, SHIFT, false, true),
            Some(Mapped::WideSpace)
        );
        assert_eq!(map(&on, VK_SPACE, SHIFT, false, false), None);
        assert_eq!(map(&on, VK_SPACE, CTRL, false, true), None);
    }

    #[test]
    fn henkan_keeps_converting_while_composing() {
        let next = Some(Mapped::Action(UserAction::Space));
        assert_eq!(map(&custom(), VK_CONVERT, PLAIN, true, true), next);
        assert_eq!(
            map(&KeyConfig::default(), VK_CONVERT, PLAIN, true, true),
            next
        );
    }

    #[test]
    fn template_shortcuts_differ_between_ms_ime_and_atok() {
        let ms = KeyConfig::default();
        let atok = KeyConfig {
            template: "atok".to_string(),
            ..KeyConfig::default()
        };
        let half_latin = Some(Mapped::Action(UserAction::Function(Function::Ten)));
        assert_eq!(map(&ms, 0x54, CTRL, true, true), half_latin);
        assert_eq!(map(&atok, 0x54, CTRL, true, true), None);
        assert_eq!(map(&atok, VK_OEM_AT, CTRL, true, true), half_latin);
        assert_eq!(map(&ms, 0x4D, CTRL, true, true), None);
        assert_eq!(
            map(&atok, 0x4D, CTRL, true, true),
            Some(Mapped::Action(UserAction::Enter))
        );
        // 入力中でなければ、Ctrl のショートカットはアプリに渡す
        assert_eq!(map(&atok, 0x48, CTRL, false, true), None);
        let alt_gr = Modifiers { alt: true, ..CTRL };
        assert_eq!(map(&atok, 0x48, alt_gr, true, true), None);
    }

    #[test]
    fn settings_are_read_only_for_keys_that_can_be_mapped() {
        // 入力中でない Ctrl+C は読まない。Ctrl+Space・変換・無変換、入力中の Ctrl+文字は読む
        assert!(!is_configurable(0x43, CTRL, false));
        assert!(is_configurable(0x43, CTRL, true));
        assert!(is_configurable(VK_SPACE, CTRL, false));
        assert!(is_configurable(VK_SPACE, SHIFT, false));
        assert!(is_configurable(VK_CONVERT, PLAIN, false));
        assert!(!is_configurable(VK_SPACE, PLAIN, false));
        assert!(!is_configurable(0x41, PLAIN, true));
    }

    #[test]
    fn broken_settings_fall_back_to_defaults() {
        assert_eq!(parse(b"not json"), KeyConfig::default());
        assert_eq!(parse(br#"{"keys":5}"#), KeyConfig::default());
        let bom = b"\xef\xbb\xbf{\"keys\":{\"custom\":true}}";
        assert!(parse(bom).custom);
    }
}
