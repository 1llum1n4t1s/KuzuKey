//! キーテンプレートと、キーの割り当て（`%APPDATA%\KuzuKey\settings.json` の `keys`）。
//!
//! この DLL は全アプリに読み込まれるので、設定は読むだけで、読めなければ既定値にする
//! （`shared::AppConfig` は 1 項目でも読めないと全体を捨てるので使わない）。
//! AppContainer のアプリ（ストアアプリ、Windows の検索など）はこのファイルを読めないので、server に尋ねる
//! （`settings.rs`、`docs/agents/settings-flow.md`）。

use shared::KeyConfig;

use super::user_action::{Function, Navigation, UserAction};

const VK_SPACE: usize = 0x20;
const VK_CONVERT: usize = 0x1C;
const VK_NONCONVERT: usize = 0x1D;
const VK_OEM_AT: usize = 0xC0; // 日本語キーボードの @
const VK_OEM_OPEN_BRACKET: usize = 0xDB; // 日本語キーボードの [
const VK_OEM_COLON: usize = 0xBA; // 日本語キーボードの :
const VK_OEM_SEMICOLON: usize = 0xBB; // 日本語キーボードの ;
const VK_LEFT: usize = 0x25;
const VK_UP: usize = 0x26;
const VK_RIGHT: usize = 0x27;
const VK_DOWN: usize = 0x28;

/// キーテンプレート。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Template {
    MsIme,
    Atok,
    MacOs,
}

impl Template {
    pub fn of(config: &KeyConfig) -> Self {
        match config.template.as_str() {
            "atok" => Template::Atok,
            "macos" => Template::MacOs,
            _ => Template::MsIme,
        }
    }
}

/// Microsoft IME の入力中・変換中の Ctrl キー（Windows 11 の実機で確かめた動き）。
/// Ctrl+↑ は実機では未確認で、以前のバージョンの IME のキー設定の表に合わせている。
/// 変換中の Ctrl+← → は本家（先頭・末尾へ）と違い、文節を 1 つずつ移る（好きな順に候補を選ぶため）。
fn ms_ime_ctrl(key: usize) -> Option<UserAction> {
    Some(match key {
        0x55 => UserAction::Function(Function::Six), // Ctrl+U: ひらがな
        0x49 => UserAction::Function(Function::Seven), // Ctrl+I: 全角カタカナ
        0x4F => UserAction::Function(Function::Eight), // Ctrl+O: 半角カタカナ
        0x50 => UserAction::Function(Function::Nine), // Ctrl+P: 全角英数
        0x54 => UserAction::Function(Function::Ten), // Ctrl+T: 半角英数
        0x41 => UserAction::Home,                    // Ctrl+A: 先頭へ
        0x46 => UserAction::End,                     // Ctrl+F: 末尾へ
        VK_LEFT => UserAction::CtrlArrow(Navigation::Left),
        VK_RIGHT => UserAction::CtrlArrow(Navigation::Right),
        0x53 => UserAction::Navigation(Navigation::Left), // Ctrl+S
        0x44 => UserAction::Navigation(Navigation::Right), // Ctrl+D
        0x45 => UserAction::Navigation(Navigation::Up),   // Ctrl+E: 前の候補
        0x58 => UserAction::Navigation(Navigation::Down), // Ctrl+X: 次の候補
        VK_UP => UserAction::HeadOrPrevious,
        0x4B => UserAction::Resize(-1),             // Ctrl+K
        0x4C => UserAction::Resize(1),              // Ctrl+L
        0x47 => UserAction::Delete,                 // Ctrl+G
        0x48 => UserAction::Backspace,              // Ctrl+H
        0x4D => UserAction::Enter,                  // Ctrl+M
        0x4E | VK_DOWN => UserAction::CommitClause, // Ctrl+N: 注目している文節を確定
        0x5A => UserAction::Revert,                 // Ctrl+Z: 読みに戻す
        _ => return None,
    })
}

/// ATOK の Ctrl キー（公式の「ショートカットキー一覧（ATOKスタイル）」）。
fn atok_ctrl(key: usize) -> Option<UserAction> {
    Some(match key {
        0x55 => UserAction::Function(Function::Six), // Ctrl+U: ひらがな
        0x49 => UserAction::Function(Function::Seven), // Ctrl+I: カタカナ
        0x4F => UserAction::Function(Function::Eight), // Ctrl+O: 半角
        0x50 => UserAction::Function(Function::Nine), // Ctrl+P: 全角英数
        VK_OEM_AT => UserAction::Function(Function::Ten), // Ctrl+@: 半角英数
        VK_LEFT => UserAction::Home,                 // 先頭（の文節）へ
        VK_RIGHT => UserAction::End,                 // 末尾（の文節）へ
        VK_UP => UserAction::Navigation(Navigation::Up),
        VK_DOWN => UserAction::Space, // Ctrl+↓: 次の候補（素の ↓ は部分確定）
        0x4B => UserAction::Navigation(Navigation::Left), // Ctrl+K: ← と同じ
        0x4C => UserAction::Navigation(Navigation::Right), // Ctrl+L: → と同じ
        0x47 => UserAction::Delete,   // Ctrl+G
        0x48 => UserAction::Backspace, // Ctrl+H
        0x4D => UserAction::Enter,    // Ctrl+M: 確定
        0x4E => UserAction::CommitClause, // Ctrl+N: 部分確定
        VK_OEM_OPEN_BRACKET => UserAction::Escape, // Ctrl+[: 全文字削除
        _ => return None,
    })
}

/// macOS の日本語入力の Ctrl キー（Apple のガイドの「Mac」の割り当て）。
fn macos_ctrl(key: usize) -> Option<UserAction> {
    Some(match key {
        0x4A => UserAction::Function(Function::Six), // Ctrl+J: ひらがな
        0x4B => UserAction::Function(Function::Seven), // Ctrl+K: カタカナ
        0x4C => UserAction::Function(Function::Nine), // Ctrl+L: 全角英字
        VK_OEM_SEMICOLON => UserAction::Function(Function::Eight), // Ctrl+;: 半角
        VK_OEM_COLON => UserAction::Function(Function::Ten), // Ctrl+:: 半角英字
        0x4E => UserAction::Navigation(Navigation::Down), // Ctrl+N: 次の候補
        0x50 => UserAction::Navigation(Navigation::Up), // Ctrl+P: 前の候補
        0x45 => UserAction::Navigation(Navigation::Up), // Ctrl+E
        0x58 => UserAction::Navigation(Navigation::Down), // Ctrl+X
        0x53 => UserAction::Navigation(Navigation::Left), // Ctrl+S
        0x44 => UserAction::Navigation(Navigation::Right), // Ctrl+D
        0x57 | 0x4F => UserAction::Resize(1),        // Ctrl+W・Ctrl+O: 文節を伸ばす
        0x49 => UserAction::Resize(-1),              // Ctrl+I: 文節を縮める
        0x48 => UserAction::Backspace,               // Ctrl+H
        _ => return None,
    })
}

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

/// server から受け取った `keys` の JSON（空なら既定値）。
pub fn parse_keys_json(json: &str) -> KeyConfig {
    serde_json::from_str::<KeyConfig>(json)
        .unwrap_or_default()
        .sanitized()
}

/// 設定ファイルの JSON から `keys` を取り出す（読めなければ既定値）。
pub fn keys_from(value: Option<&serde_json::Value>) -> KeyConfig {
    value
        .and_then(|value| value.get("keys").cloned())
        .and_then(|keys| serde_json::from_value::<KeyConfig>(keys).ok())
        .unwrap_or_default()
        .sanitized()
}

/// 設定を読む必要があるキーかどうか。それ以外のキーではファイルを開かない
/// （入力中でない Ctrl+C などは、全アプリで毎回通るので読まない）。
pub fn is_configurable(key: usize, modifiers: Modifiers, composing: bool, kana: bool) -> bool {
    let plain = !modifiers.ctrl && !modifiers.alt;
    matches!(key, VK_CONVERT | VK_NONCONVERT)
        || (key == VK_SPACE && (modifiers.ctrl || modifiers.shift || kana))
        || (composing && modifiers.ctrl && !modifiers.alt && !modifiers.shift)
        // 数字の幅
        || (kana && plain && !modifiers.shift && matches!(key, 0x30..=0x39 | 0x60..=0x69))
}

/// Ctrl を足した移動・削除のキー。入力中にアプリに渡すと、入力中の文字列や周りの文章が
/// 動いたり消えたりする（Ctrl+PageUp・PageDown はアプリのタブの切り替えなので含めない）。
pub fn keeps_from_app(key: usize, modifiers: Modifiers) -> bool {
    // VK_BACK・VK_END〜VK_DOWN（Home と方向キーを含む）・VK_DELETE
    modifiers.ctrl && !modifiers.alt && matches!(key, 0x08 | 0x23..=0x28 | 0x2E)
}

/// ひらがなで打つ数字を全角にするか。「自動」では、テンキーだけ半角。
pub fn wide_digit(config: &KeyConfig, key: usize) -> bool {
    match config.number_width.as_str() {
        "full" => true,
        "half" => false,
        _ => !(0x60..=0x69).contains(&key),
    }
}

/// ボタンに出す、言い換えのキーの表記。「なし」なら `None`。
pub fn rewrite_key_label(config: &KeyConfig) -> Option<&'static str> {
    match config.rewrite.as_str() {
        "ctrl-henkan" => Some("Ctrl+変換"),
        "ctrl-shift-space" => Some("Ctrl+Shift+Space"),
        _ => None,
    }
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

    // 言い換えのキーは、`custom` に関係なく、入力していないときだけ
    let rewrite = match config.rewrite.as_str() {
        "ctrl-henkan" => key == VK_CONVERT && ctrl && !shift,
        "ctrl-shift-space" => key == VK_SPACE && ctrl && shift,
        _ => false,
    };
    if rewrite && !composing {
        return Some(Mapped::Action(UserAction::Rewrite));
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
            _ => {}
        }
    }

    // 入力していないときの Space（ひらがな）は、設定の幅にする。Shift を足すと反対の幅（別幅スペース）。
    // 半角は、アプリに渡す
    let unassigned = shift && config.custom && config.shift_space == "none";
    if key == VK_SPACE && !composing && kana && !ctrl && !unassigned {
        return ((config.space_width != "half") != shift).then_some(Mapped::WideSpace);
    }

    // 変換中の Shift + Space・変換は前の候補（割り当てた IME のオンオフがあれば、上でそちらを使う）
    if composing && shift && !ctrl && matches!(key, VK_SPACE | VK_CONVERT) {
        return Some(Mapped::Action(UserAction::Navigation(Navigation::Up)));
    }

    // 入力していないときの変換キーは、選択した文字列の再変換（ATOK は Shift を足しても同じ）。
    // 割り当てた IME のオンオフがあれば、上でそちらを使う。選択が無ければ、アプリに渡る
    if !composing
        && !ctrl
        && key == VK_CONVERT
        && (!shift || Template::of(config) == Template::Atok)
    {
        return Some(Mapped::Action(UserAction::Reconvert));
    }

    if !composing || shift {
        return None;
    }
    if !ctrl {
        // 入力中の変換キーは次の候補、無変換キーはかなの切り替え
        return match key {
            VK_CONVERT => Some(Mapped::Action(UserAction::Space)),
            VK_NONCONVERT => Some(Mapped::Action(UserAction::CycleKana)),
            _ => None,
        };
    }

    let action = match Template::of(config) {
        Template::MsIme => ms_ime_ctrl(key),
        Template::Atok => atok_ctrl(key),
        Template::MacOs => macos_ctrl(key),
    }?;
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
        assert_eq!(map(&on, VK_SPACE, SHIFT, false, false), None);
        assert_eq!(map(&on, VK_SPACE, CTRL, false, true), None);
    }

    #[test]
    fn space_width_follows_the_setting() {
        let auto = KeyConfig::default();
        let half = KeyConfig {
            space_width: "half".to_string(),
            ..KeyConfig::default()
        };
        let wide = Some(Mapped::WideSpace);
        assert_eq!(map(&auto, VK_SPACE, PLAIN, false, true), wide);
        assert_eq!(map(&auto, VK_SPACE, SHIFT, false, true), None);
        assert_eq!(map(&auto, VK_SPACE, PLAIN, false, false), None);
        assert_eq!(map(&half, VK_SPACE, PLAIN, false, true), None);
        assert_eq!(map(&half, VK_SPACE, SHIFT, false, true), wide);
        // 割り当てが「なし」の Shift + Space は、アプリに渡す
        let none = KeyConfig {
            shift_space: "none".to_string(),
            space_width: "half".to_string(),
            ..custom()
        };
        assert_eq!(map(&none, VK_SPACE, SHIFT, false, true), None);
    }

    #[test]
    fn auto_number_width_keeps_the_numpad_half() {
        let auto = KeyConfig::default();
        assert!(wide_digit(&auto, 0x31));
        assert!(!wide_digit(&auto, 0x61));
    }

    #[test]
    fn shift_space_goes_back_while_composing() {
        let previous = Some(Mapped::Action(UserAction::Navigation(Navigation::Up)));
        assert_eq!(
            map(&KeyConfig::default(), VK_SPACE, SHIFT, true, true),
            previous
        );
        assert_eq!(map(&custom(), VK_SPACE, SHIFT, true, true), previous);
        // 割り当てた IME のオンオフは、入力中でもそちらを使う
        let toggle = KeyConfig {
            shift_space: "ime-toggle".to_string(),
            ..custom()
        };
        assert_eq!(
            map(&toggle, VK_SPACE, SHIFT, true, true),
            Some(Mapped::Action(UserAction::ToggleInputMode))
        );
    }

    #[test]
    fn henkan_keeps_converting_while_composing() {
        let next = Some(Mapped::Action(UserAction::Space));
        assert_eq!(map(&custom(), VK_CONVERT, PLAIN, true, true), next);
        assert_eq!(
            map(&KeyConfig::default(), VK_CONVERT, PLAIN, true, true),
            next
        );
        // Shift を足すと前の候補（ATOK でも、入力中は再変換にしない）
        let atok = KeyConfig {
            template: "atok".to_string(),
            ..KeyConfig::default()
        };
        let previous = Some(Mapped::Action(UserAction::Navigation(Navigation::Up)));
        for config in [KeyConfig::default(), atok] {
            assert_eq!(map(&config, VK_CONVERT, SHIFT, true, true), previous);
        }
    }

    #[test]
    fn the_rewrite_key_follows_the_setting() {
        let rewrite = Some(Mapped::Action(UserAction::Rewrite));
        let ctrl_shift = Modifiers {
            ctrl: true,
            shift: true,
            alt: false,
        };
        for template in ["ms-ime", "atok", "macos"] {
            // `custom` に関係なく使う
            for custom in [false, true] {
                for (setting, henkan, space, label) in [
                    ("ctrl-henkan", true, false, Some("Ctrl+変換")),
                    ("ctrl-shift-space", false, true, Some("Ctrl+Shift+Space")),
                    ("none", false, false, None),
                ] {
                    let config = KeyConfig {
                        template: template.to_string(),
                        custom,
                        rewrite: setting.to_string(),
                        ..KeyConfig::default()
                    };
                    assert_eq!(rewrite_key_label(&config), label);
                    for kana in [true, false] {
                        let mapped = |key, modifiers, composing| {
                            map(&config, key, modifiers, composing, kana) == rewrite
                        };
                        assert_eq!(mapped(VK_CONVERT, CTRL, false), henkan);
                        assert_eq!(mapped(VK_SPACE, ctrl_shift, false), space);
                        // 入力中は使わない
                        assert!(!mapped(VK_CONVERT, CTRL, true));
                        assert!(!mapped(VK_SPACE, ctrl_shift, true));
                        assert!(is_configurable(VK_CONVERT, CTRL, false, kana));
                        assert!(is_configurable(VK_SPACE, ctrl_shift, false, kana));
                    }
                }
            }
        }
    }

    #[test]
    fn henkan_reconverts_when_not_composing() {
        let reconvert = Some(Mapped::Action(UserAction::Reconvert));
        for template in ["ms-ime", "atok", "macos"] {
            let config = KeyConfig {
                template: template.to_string(),
                ..KeyConfig::default()
            };
            let shifted = (template == "atok").then_some(Mapped::Action(UserAction::Reconvert));
            for kana in [true, false] {
                assert_eq!(map(&config, VK_CONVERT, PLAIN, false, kana), reconvert);
                assert_eq!(map(&config, VK_CONVERT, SHIFT, false, kana), shifted);
                // Ctrl+変換は再変換ではなく、言い換え
                assert_eq!(
                    map(&config, VK_CONVERT, CTRL, false, kana),
                    Some(Mapped::Action(UserAction::Rewrite))
                );
            }
        }

        // 割り当てた IME のオンオフは、再変換より優先する。「なし」ならテンプレートどおり
        for (henkan, expected) in [
            ("ime-on", Some(Mapped::ImeOn)),
            ("ime-off", Some(Mapped::ImeOff)),
            (
                "ime-toggle",
                Some(Mapped::Action(UserAction::ToggleInputMode)),
            ),
            ("none", Some(Mapped::Action(UserAction::Reconvert))),
        ] {
            let config = KeyConfig {
                henkan: henkan.to_string(),
                ..custom()
            };
            assert_eq!(map(&config, VK_CONVERT, PLAIN, false, true), expected);
        }
    }

    #[test]
    fn muhenkan_cycles_kana_while_composing_unless_assigned() {
        let cycle = Some(Mapped::Action(UserAction::CycleKana));
        assert_eq!(
            map(&KeyConfig::default(), VK_NONCONVERT, PLAIN, true, true),
            cycle
        );
        // 割り当てた IME のオフは、入力中でもそちらを使う
        assert_eq!(
            map(&custom(), VK_NONCONVERT, PLAIN, true, true),
            Some(Mapped::ImeOff)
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
        let macos = KeyConfig {
            template: "macos".to_string(),
            ..KeyConfig::default()
        };
        assert_eq!(map(&macos, VK_OEM_COLON, CTRL, true, true), half_latin);
        assert_eq!(
            map(&ms, VK_UP, CTRL, true, true),
            Some(Mapped::Action(UserAction::HeadOrPrevious))
        );
        // ATOK の Ctrl+↓ は、素の ↓（部分確定）と違って次の候補
        assert_eq!(
            map(&atok, VK_DOWN, CTRL, true, true),
            Some(Mapped::Action(UserAction::Space))
        );
        // 同じ Ctrl+K が、Microsoft IME では文節の縮小、ATOK では左、macOS ではカタカナ
        assert_eq!(
            map(&ms, 0x4B, CTRL, true, true),
            Some(Mapped::Action(UserAction::Resize(-1)))
        );
        assert_eq!(
            map(&atok, 0x4B, CTRL, true, true),
            Some(Mapped::Action(UserAction::Navigation(Navigation::Left)))
        );
        assert_eq!(
            map(&macos, 0x4B, CTRL, true, true),
            Some(Mapped::Action(UserAction::Function(Function::Seven)))
        );
        assert_eq!(
            map(&atok, 0x4D, CTRL, true, true),
            Some(Mapped::Action(UserAction::Enter))
        );
        // 入力中でなければ、Ctrl のショートカットはアプリに渡す
        assert_eq!(map(&atok, 0x48, CTRL, false, true), None);
        let alt_gr = Modifiers { alt: true, ..CTRL };
        assert_eq!(map(&atok, 0x48, alt_gr, true, true), None);
    }
}
