use shared::KeyConfig;

use super::user_action::{Function, Navigation, UserAction};

const VK_IME_ON: usize = 0x16;
const VK_IME_OFF: usize = 0x1A;
const VK_SPACE: usize = 0x20;
const VK_CONVERT: usize = 0x1C;
const VK_NONCONVERT: usize = 0x1D;
const VK_OEM_AT: usize = 0xC0;
const VK_OEM_OPEN_BRACKET: usize = 0xDB;
const VK_OEM_COLON: usize = 0xBA;
const VK_OEM_SEMICOLON: usize = 0xBB;
const VK_LEFT: usize = 0x25;
const VK_UP: usize = 0x26;
const VK_RIGHT: usize = 0x27;
const VK_DOWN: usize = 0x28;
const VK_DELETE: usize = 0x2E;
const VK_BACK: usize = 0x08;
const VK_RETURN: usize = 0x0D;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Template {
    MsIme,
    Atok,
    MacOs,
    Mozc,
}

impl Template {
    pub fn of(config: &KeyConfig) -> Self {
        match config.template.as_str() {
            "atok" => Template::Atok,
            "macos" => Template::MacOs,
            "mozc" => Template::Mozc,
            _ => Template::MsIme,
        }
    }
}

fn ms_ime_ctrl(key: usize) -> Option<UserAction> {
    Some(match key {
        0x55 => UserAction::Function(Function::Six),
        0x49 => UserAction::Function(Function::Seven),
        0x4F => UserAction::Function(Function::Eight),
        0x50 => UserAction::Function(Function::Nine),
        0x54 => UserAction::Function(Function::Ten),
        0x41 => UserAction::Home,
        0x46 => UserAction::End,
        VK_LEFT => UserAction::CtrlArrow(Navigation::Left),
        VK_RIGHT => UserAction::CtrlArrow(Navigation::Right),
        0x53 => UserAction::Navigation(Navigation::Left),
        0x44 => UserAction::Navigation(Navigation::Right),
        0x45 => UserAction::Navigation(Navigation::Up),
        0x58 => UserAction::Navigation(Navigation::Down),
        VK_UP => UserAction::HeadOrPrevious,
        0x4B => UserAction::Resize(-1),
        0x4C => UserAction::Resize(1),
        0x47 => UserAction::Delete,
        0x48 => UserAction::Backspace,
        0x4D => UserAction::Enter,
        0x4E | VK_DOWN => UserAction::CommitClause,
        0x5A => UserAction::Revert,
        _ => return None,
    })
}

fn atok_ctrl(key: usize) -> Option<UserAction> {
    Some(match key {
        0x55 => UserAction::Function(Function::Six),
        0x49 => UserAction::Function(Function::Seven),
        0x4F => UserAction::Function(Function::Eight),
        0x50 => UserAction::Function(Function::Nine),
        VK_OEM_AT => UserAction::Function(Function::Ten),
        VK_LEFT => UserAction::Home,
        VK_RIGHT => UserAction::End,
        VK_UP => UserAction::Navigation(Navigation::Up),
        VK_DOWN => UserAction::Space,
        0x4B => UserAction::Navigation(Navigation::Left),
        0x4C => UserAction::Navigation(Navigation::Right),
        0x47 => UserAction::Delete,
        0x48 => UserAction::Backspace,
        0x4D => UserAction::Enter,
        0x4E => UserAction::CommitClause,
        VK_OEM_OPEN_BRACKET => UserAction::Escape,
        _ => return None,
    })
}

fn macos_ctrl(key: usize) -> Option<UserAction> {
    Some(match key {
        0x4A => UserAction::Function(Function::Six),
        0x4B => UserAction::Function(Function::Seven),
        0x4C => UserAction::Function(Function::Nine),
        VK_OEM_SEMICOLON => UserAction::Function(Function::Eight),
        VK_OEM_COLON => UserAction::Function(Function::Ten),
        0x4E => UserAction::Navigation(Navigation::Down),
        0x50 => UserAction::Navigation(Navigation::Up),
        0x45 => UserAction::Navigation(Navigation::Up),
        0x58 => UserAction::Navigation(Navigation::Down),
        0x53 => UserAction::Navigation(Navigation::Left),
        0x44 => UserAction::Navigation(Navigation::Right),
        0x57 | 0x4F => UserAction::Resize(1),
        0x49 => UserAction::Resize(-1),
        0x48 => UserAction::Backspace,
        _ => return None,
    })
}

fn mozc_ctrl(key: usize) -> Option<UserAction> {
    Some(match key {
        0x55 => UserAction::Function(Function::Six),
        0x49 => UserAction::Function(Function::Seven),
        0x4F => UserAction::Function(Function::Eight),
        0x50 => UserAction::Function(Function::Nine),
        0x54 => UserAction::Function(Function::Ten),
        0x41 | VK_LEFT => UserAction::Home,
        0x46 | VK_RIGHT => UserAction::End,
        0x53 => UserAction::Navigation(Navigation::Left),
        0x44 => UserAction::Navigation(Navigation::Right),
        0x45 | VK_UP => UserAction::HeadOrPrevious,
        0x58 => UserAction::EndOrNext,
        0x4E | VK_DOWN => UserAction::EndOrCommitFirst,
        0x4B => UserAction::Resize(-1),
        0x4C => UserAction::Resize(1),
        0x47 => UserAction::Delete,
        0x48 | VK_BACK => UserAction::Backspace,
        0x4D | VK_RETURN => UserAction::Enter,
        0x5A => UserAction::Escape,
        VK_DELETE => UserAction::ForgetCandidate,
        _ => return None,
    })
}

#[derive(Debug, PartialEq)]
pub enum Mapped {
    Action(UserAction),
    ImeOn,
    ImeOff,
    WideSpace,
}

#[derive(Debug, Clone, Copy)]
pub struct Modifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

pub fn parse_keys_json(json: &str) -> KeyConfig {
    serde_json::from_str::<KeyConfig>(json)
        .unwrap_or_default()
        .sanitized()
}

pub fn keys_from(value: Option<&serde_json::Value>) -> KeyConfig {
    value
        .and_then(|value| value.get("keys").cloned())
        .and_then(|keys| serde_json::from_value::<KeyConfig>(keys).ok())
        .unwrap_or_default()
        .sanitized()
}

pub fn ime_key(key: usize) -> Option<Mapped> {
    match key {
        VK_IME_ON => Some(Mapped::ImeOn),
        VK_IME_OFF => Some(Mapped::ImeOff),
        _ => None,
    }
}

pub fn is_configurable(key: usize, modifiers: Modifiers, composing: bool, kana: bool) -> bool {
    let plain = !modifiers.ctrl && !modifiers.alt;
    matches!(key, VK_CONVERT | VK_NONCONVERT)
        || (key == VK_SPACE && (modifiers.ctrl || modifiers.shift || kana))
        || (composing && modifiers.ctrl && !modifiers.alt && !modifiers.shift)
        || (kana && plain && !modifiers.shift && matches!(key, 0x30..=0x39 | 0x60..=0x69))
}

pub fn keeps_from_app(key: usize, modifiers: Modifiers) -> bool {
    modifiers.ctrl && !modifiers.alt && matches!(key, 0x08 | 0x23..=0x28 | 0x2E)
}

pub fn wide_digit(config: &KeyConfig, key: usize) -> bool {
    match config.number_width.as_str() {
        "full" => true,
        "half" => false,
        _ => !(0x60..=0x69).contains(&key),
    }
}

pub fn rewrite_key_label(config: &KeyConfig) -> Option<&'static str> {
    match config.rewrite.as_str() {
        "ctrl-henkan" => Some("Ctrl+変換"),
        "ctrl-shift-space" => Some("Ctrl+Shift+Space"),
        _ => None,
    }
}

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
            Some("ime-on") if !composing => return Some(Mapped::ImeOn),
            _ => {}
        }
    }

    let unassigned = shift && config.custom && config.shift_space == "none";
    if key == VK_SPACE && !composing && kana && !ctrl && !unassigned {
        return ((config.space_width != "half") != shift).then_some(Mapped::WideSpace);
    }

    if composing && shift && !ctrl && Template::of(config) == Template::Mozc {
        match key {
            VK_SPACE => return Some(Mapped::Action(UserAction::SpaceOrPrevious)),
            VK_NONCONVERT => return Some(Mapped::Action(UserAction::Function(Function::Nine))),
            _ => {}
        }
    }

    if composing && shift && !ctrl && matches!(key, VK_SPACE | VK_CONVERT) {
        return Some(Mapped::Action(UserAction::Navigation(Navigation::Up)));
    }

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
        Template::Mozc => mozc_ctrl(key),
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
    fn dedicated_ime_keys_do_not_toggle() {
        assert_eq!(ime_key(0x16), Some(Mapped::ImeOn));
        assert_eq!(ime_key(0x1A), Some(Mapped::ImeOff));
        for key in [0x19, VK_CONVERT, VK_NONCONVERT, 0xF3, 0xF4] {
            assert_eq!(ime_key(key), None);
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
        for template in ["ms-ime", "atok", "macos", "mozc"] {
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
        for template in ["ms-ime", "atok", "macos", "mozc"] {
            let config = KeyConfig {
                template: template.to_string(),
                ..KeyConfig::default()
            };
            let shifted = (template == "atok").then_some(Mapped::Action(UserAction::Reconvert));
            for kana in [true, false] {
                assert_eq!(map(&config, VK_CONVERT, PLAIN, false, kana), reconvert);
                assert_eq!(map(&config, VK_CONVERT, SHIFT, false, kana), shifted);
                assert_eq!(
                    map(&config, VK_CONVERT, CTRL, false, kana),
                    Some(Mapped::Action(UserAction::Rewrite))
                );
            }
        }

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
        assert_eq!(
            map(&custom(), VK_NONCONVERT, PLAIN, true, true),
            Some(Mapped::ImeOff)
        );
    }

    #[test]
    fn mozc_keys_follow_its_own_keymap() {
        let mozc = KeyConfig {
            template: "mozc".to_string(),
            ..KeyConfig::default()
        };
        let action = |key, modifiers| match map(&mozc, key, modifiers, true, true) {
            Some(Mapped::Action(action)) => Some(action),
            _ => None,
        };
        for (key, expected) in [
            (VK_LEFT, UserAction::Home),
            (VK_RIGHT, UserAction::End),
            (VK_UP, UserAction::HeadOrPrevious),
            (0x45, UserAction::HeadOrPrevious),
            (0x58, UserAction::EndOrNext),
            (VK_DOWN, UserAction::EndOrCommitFirst),
            (0x4E, UserAction::EndOrCommitFirst),
            (0x5A, UserAction::Escape),
            (VK_DELETE, UserAction::ForgetCandidate),
            (VK_BACK, UserAction::Backspace),
            (VK_RETURN, UserAction::Enter),
            (0x54, UserAction::Function(Function::Ten)),
        ] {
            assert_eq!(action(key, CTRL), Some(expected), "{key:#x}");
        }
        assert_eq!(action(VK_SPACE, SHIFT), Some(UserAction::SpaceOrPrevious));
        assert_eq!(
            action(VK_CONVERT, SHIFT),
            Some(UserAction::Navigation(Navigation::Up))
        );
        assert_eq!(
            action(VK_NONCONVERT, SHIFT),
            Some(UserAction::Function(Function::Nine))
        );
        assert_eq!(map(&mozc, 0x5A, CTRL, false, true), None);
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
        assert_eq!(
            map(&atok, VK_DOWN, CTRL, true, true),
            Some(Mapped::Action(UserAction::Space))
        );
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
        assert_eq!(map(&atok, 0x48, CTRL, false, true), None);
        let alt_gr = Modifiers { alt: true, ..CTRL };
        assert_eq!(map(&atok, 0x48, alt_gr, true, true), None);
    }
}
