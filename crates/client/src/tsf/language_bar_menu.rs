use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, POINT},
        UI::{
            Input::KeyboardAndMouse::GetFocus,
            WindowsAndMessaging::{
                AppendMenuW, CheckMenuRadioItem, CreatePopupMenu, CreateWindowExW, DestroyMenu,
                DestroyWindow, SetForegroundWindow, TrackPopupMenu, HMENU, MF_BYCOMMAND,
                MF_SEPARATOR, MF_STRING, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_TOPALIGN,
                TPM_WORKAREA, WS_EX_TOOLWINDOW, WS_POPUP,
            },
        },
    },
};

use anyhow::Result;

use crate::engine::input_mode::InputMode;

const ID_KANA: u32 = 1;
const ID_LATIN: u32 = 2;
const ID_DICTIONARY: u32 = 3;
const ID_SETTINGS: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MenuChoice {
    Kana,
    Latin,
    Dictionary,
    Settings,
}

struct Menu(HMENU);

impl Drop for Menu {
    fn drop(&mut self) {
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

struct Owner {
    hwnd: HWND,
    temporary: bool,
}

impl Owner {
    fn new() -> Result<Self> {
        let focus = unsafe { GetFocus() };
        if !focus.is_invalid() {
            return Ok(Self {
                hwnd: focus,
                temporary: false,
            });
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )?
        };
        let _ = unsafe { SetForegroundWindow(hwnd) };
        Ok(Self {
            hwnd,
            temporary: true,
        })
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        if self.temporary {
            let _ = unsafe { DestroyWindow(self.hwnd) };
        }
    }
}

pub fn show(point: POINT, mode: &InputMode) -> Result<Option<MenuChoice>> {
    let menu = Menu(unsafe { CreatePopupMenu()? });
    unsafe {
        AppendMenuW(menu.0, MF_STRING, ID_KANA as usize, w!("ひらがな"))?;
        AppendMenuW(menu.0, MF_STRING, ID_LATIN as usize, w!("半角英数"))?;
        AppendMenuW(menu.0, MF_SEPARATOR, 0, None)?;
        AppendMenuW(
            menu.0,
            MF_STRING,
            ID_DICTIONARY as usize,
            w!("ユーザー辞書"),
        )?;
        AppendMenuW(menu.0, MF_STRING, ID_SETTINGS as usize, w!("設定"))?;
        let current = match mode {
            InputMode::Kana => ID_KANA,
            InputMode::Latin => ID_LATIN,
        };
        CheckMenuRadioItem(menu.0, ID_KANA, ID_LATIN, current, MF_BYCOMMAND.0)?;
    }

    let owner = Owner::new()?;
    let selected = unsafe {
        TrackPopupMenu(
            menu.0,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN | TPM_TOPALIGN | TPM_WORKAREA,
            point.x,
            point.y,
            None,
            owner.hwnd,
            None,
        )
    };

    Ok(match selected.0 as u32 {
        ID_KANA => Some(MenuChoice::Kana),
        ID_LATIN => Some(MenuChoice::Latin),
        ID_DICTIONARY => Some(MenuChoice::Dictionary),
        ID_SETTINGS => Some(MenuChoice::Settings),
        _ => None,
    })
}
