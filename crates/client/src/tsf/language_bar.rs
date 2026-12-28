use shared::proto::open_settings_request::Page;
use windows::{
    core::{IUnknown, IUnknownImpl as _, Interface as _, Ref, BOOL, BSTR, GUID, PCWSTR},
    Win32::{
        Foundation::{E_INVALIDARG, POINT, RECT},
        System::Ole::CONNECT_E_CANNOTCONNECT,
        UI::{
            TextServices::{
                ITfLangBarItemButton, ITfLangBarItemButton_Impl, ITfLangBarItemSink,
                ITfLangBarItem_Impl, ITfMenu, ITfSource_Impl, TfLBIClick, GUID_LBI_INPUTMODE,
                TF_LANGBARITEMINFO, TF_LBI_CLK_RIGHT, TF_LBI_STYLE_BTN_BUTTON,
            },
            WindowsAndMessaging::{
                AllowSetForegroundWindow, LoadImageW, ASFW_ANY, HICON, IMAGE_ICON, LR_DEFAULTCOLOR,
            },
        },
    },
};

use crate::{
    engine::{
        composition::{switch_mode, CompositionState},
        input_mode::InputMode,
        ipc_service::IPCService,
        state::IMEState,
        theme::get_theme,
    },
    globals::{DllModule, GUID_TEXT_SERVICE, TEXTSERVICE_LANGBARITEMSINK_COOKIE},
    guard,
};

use anyhow::{Context as _, Result};

use super::{
    factory::TextServiceFactory_Impl,
    language_bar_menu::{self, MenuChoice},
};

const INFO: TF_LANGBARITEMINFO = TF_LANGBARITEMINFO {
    clsidService: GUID_TEXT_SERVICE,
    guidItem: GUID_LBI_INPUTMODE,
    dwStyle: TF_LBI_STYLE_BTN_BUTTON,
    ulSort: 0,
    szDescription: [0; 32],
};

impl TextServiceFactory_Impl {
    fn switch_input_mode(&self, mode: InputMode) -> Result<()> {
        if IMEState::get()?.input_mode == mode {
            return Ok(());
        }

        let composing = {
            let text_service = self.borrow()?;
            let composing = text_service.borrow_composition()?.state != CompositionState::None;
            composing
        };
        self.handle_action(&switch_mode(mode, composing), CompositionState::None)
    }
}

/// 設定アプリは server に起動してもらう。
fn open_settings(page: Page) -> Result<()> {
    let mut ipc_service = IPCService::connected().context("ipc_service is None")?;
    // server が起動した設定アプリの窓を前面に出せるようにする。
    // 許可できないアプリ（AppContainer など）でも、開くことはできる
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    ipc_service.open_settings(page)
}

// you need to implement these three interfaces to create a language bar item
// if not, you will get E_FAIL error in ITfLangBarItemMgr::AddItem

impl ITfLangBarItem_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn GetInfo(&self, p_info: *mut TF_LANGBARITEMINFO) -> Result<()> {
        unsafe {
            *p_info = INFO;
        }
        Ok(())
    }

    #[macros::anyhow]
    fn GetStatus(&self) -> Result<u32> {
        Ok(0)
    }

    #[macros::anyhow]
    fn Show(&self, _f_show: BOOL) -> Result<()> {
        Ok(())
    }

    // this will be shown as a tooltip when you hover the language bar item
    #[macros::anyhow]
    fn GetTooltipString(&self) -> Result<BSTR> {
        Ok(BSTR::default())
    }
}

impl ITfLangBarItemButton_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn OnClick(&self, click: TfLBIClick, pt: &POINT, _prcarea: *const RECT) -> Result<()> {
        // IMEState はロックなので、メニューや切り替えの前に手放す
        let current = IMEState::get()?.input_mode.clone();

        if click != TF_LBI_CLK_RIGHT {
            let toggled = match current {
                InputMode::Latin => InputMode::Kana,
                InputMode::Kana => InputMode::Latin,
            };
            return self.switch_input_mode(toggled);
        }

        // メニューを出している間に Deactivate されると、TSF やスレッドマネージャーが自分への参照を手放すので、
        // 戻ってくるまで持っておく
        let _keep_alive = self.to_interface::<ITfLangBarItemButton>();
        match language_bar_menu::show(*pt, &current)? {
            Some(MenuChoice::Kana) => self.switch_input_mode(InputMode::Kana),
            Some(MenuChoice::Latin) => self.switch_input_mode(InputMode::Latin),
            Some(MenuChoice::Dictionary) => open_settings(Page::Dictionary),
            Some(MenuChoice::Settings) => open_settings(Page::General),
            None => Ok(()),
        }
    }

    // this method should not be called
    #[macros::anyhow]
    fn InitMenu(&self, _pmenu: Ref<ITfMenu>) -> Result<()> {
        Ok(())
    }

    // this method should not be called
    #[macros::anyhow]
    fn OnMenuSelect(&self, _w_id: u32) -> Result<()> {
        Ok(())
    }

    #[macros::anyhow]
    fn GetIcon(&self) -> Result<HICON> {
        let hinst = DllModule::hinst()?;
        // IMEState はロックなので、レジストリとアイコンを読む前に手放す
        let input_mode = IMEState::get()?.input_mode.clone();
        let theme = get_theme()?;

        let icon_id = match input_mode {
            InputMode::Kana => {
                if theme {
                    102
                } else {
                    104
                }
            }
            InputMode::Latin => {
                if theme {
                    103
                } else {
                    105
                }
            }
        };

        unsafe {
            let handle = LoadImageW(
                Some(hinst.into()),
                PCWSTR(icon_id as *mut u16),
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTCOLOR,
            )?;

            Ok(HICON(handle.0))
        }
    }

    #[macros::anyhow]
    fn GetText(&self) -> Result<BSTR> {
        Ok(BSTR::default())
    }
}

// `macros::anyhow` はすべての失敗を E_FAIL にするので、理由を返すここは `guard` で包む
impl ITfSource_Impl for TextServiceFactory_Impl {
    fn AdviseSink(&self, riid: *const GUID, punk: Ref<IUnknown>) -> windows::core::Result<u32> {
        guard::result(|| {
            if riid.is_null() || unsafe { *riid } != ITfLangBarItemSink::IID || punk.is_null() {
                return Err(E_INVALIDARG.into());
            }

            Ok(TEXTSERVICE_LANGBARITEMSINK_COOKIE)
        })
    }

    fn UnadviseSink(&self, dw_cookie: u32) -> windows::core::Result<()> {
        guard::result(|| {
            if dw_cookie != TEXTSERVICE_LANGBARITEMSINK_COOKIE {
                return Err(CONNECT_E_CANNOTCONNECT.into());
            }

            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use windows::{core::ComObject, Win32::UI::TextServices::ITfSource};

    use crate::tsf::factory::TextServiceFactory;

    use super::*;

    #[test]
    fn tells_the_caller_why_a_sink_was_refused() {
        let source: ITfSource = ComObject::new(TextServiceFactory::default()).to_interface();
        let sink = IUnknown::from(TextServiceFactory::default());

        let refused = unsafe { source.AdviseSink(&ITfSource::IID, &sink) };
        assert_eq!(refused.map_err(|error| error.code()), Err(E_INVALIDARG));
        let refused = unsafe { source.UnadviseSink(TEXTSERVICE_LANGBARITEMSINK_COOKIE + 1) };
        assert_eq!(
            refused.map_err(|error| error.code()),
            Err(CONNECT_E_CANNOTCONNECT)
        );
    }
}
