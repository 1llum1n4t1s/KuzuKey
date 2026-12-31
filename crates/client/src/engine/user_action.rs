use crate::extension::VKeyExt;
use anyhow::{Context, Result};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardState, ToUnicode, VK_SHIFT};

#[derive(Debug, PartialEq)]
pub enum UserAction {
    Input(char),
    Backspace,
    Delete,
    Home,
    End,
    Enter,
    Space,
    Tab,
    Escape,
    Unknown,
    Navigation(Navigation),
    Function(Function),
    Number(i8),
    ToggleInputMode,
    /// 読みを、ひらがな → 全角カタカナ → 半角カタカナの順に切り替える（無変換キー）
    CycleKana,
    /// 変換中は文節を ±1 字伸び縮みさせ、入力中はカーソルを移す
    Resize(i32),
    /// 変換中は注目している文節を確定する。入力中は、ATOK では先頭の文節、ほかは表示している分の確定
    CommitClause,
    /// Microsoft IME の Ctrl+↑。入力中は文字の先頭へ、変換中と候補の一覧では前の候補
    HeadOrPrevious,
    /// Microsoft IME の Ctrl+← →。入力中は文字の先頭・末尾へ、変換中と候補の一覧では前後の文節へ
    CtrlArrow(Navigation),
    /// 変換を取り消して読みに戻す
    Revert,
    /// PageUp（false）・PageDown（true）。入力中はアプリに渡さない
    Paging(bool),
    /// 入力していないときの変換キー。選択した文字列を変換し直す
    Reconvert,
    /// 入力していないときの言い換えキー。選択した文章の言い換えを候補に出す
    Rewrite,
}

#[derive(Debug, PartialEq)]
pub enum Navigation {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, PartialEq)]
pub enum Function {
    Six,
    Seven,
    Eight,
    Nine,
    Ten,
}

impl TryFrom<usize> for UserAction {
    type Error = anyhow::Error;
    fn try_from(key_code: usize) -> Result<UserAction> {
        let action = match key_code {
            0x08 => UserAction::Backspace,
            0x09 => UserAction::Tab,
            0x0D => UserAction::Enter,
            0x20 => UserAction::Space,
            0x1B => UserAction::Escape,
            0x21 => UserAction::Paging(false),
            0x22 => UserAction::Paging(true),
            0x23 => UserAction::End,
            0x24 => UserAction::Home,
            0x2E => UserAction::Delete,

            0x25 => UserAction::Navigation(Navigation::Left),
            0x26 => UserAction::Navigation(Navigation::Up),
            0x27 => UserAction::Navigation(Navigation::Right),
            0x28 => UserAction::Navigation(Navigation::Down),

            0x30..=0x39 | 0x60..=0x69 if !VK_SHIFT.is_pressed() => match key_code {
                0x30 | 0x60 => UserAction::Number(0),
                0x31 | 0x61 => UserAction::Number(1),
                0x32 | 0x62 => UserAction::Number(2),
                0x33 | 0x63 => UserAction::Number(3),
                0x34 | 0x64 => UserAction::Number(4),
                0x35 | 0x65 => UserAction::Number(5),
                0x36 | 0x66 => UserAction::Number(6),
                0x37 | 0x67 => UserAction::Number(7),
                0x38 | 0x68 => UserAction::Number(8),
                0x39 | 0x69 => UserAction::Number(9),
                _ => UserAction::Unknown,
            },

            0x75 => UserAction::Function(Function::Six),
            0x76 => UserAction::Function(Function::Seven),
            0x77 => UserAction::Function(Function::Eight),
            0x78 => UserAction::Function(Function::Nine),
            0x79 => UserAction::Function(Function::Ten),

            0xF3 | 0xF4 => UserAction::ToggleInputMode,

            _ => {
                let key_state = {
                    let mut key_state = [0u8; 256];
                    unsafe {
                        GetKeyboardState(&mut key_state)?;
                    }
                    key_state
                };
                let unicode = {
                    let mut unicode = [0u16; 1];
                    unsafe { ToUnicode(key_code as u32, 0, Some(&key_state), &mut unicode, 0) };
                    unicode[0]
                };

                if unicode != 0 {
                    UserAction::Input(char::from_u32(unicode as u32).context("Invalid char")?)
                } else {
                    UserAction::Unknown
                }
            }
        };

        Ok(action)
    }
}
