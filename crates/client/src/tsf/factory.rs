use std::{
    cell::{Ref, RefCell, RefMut},
    ffi::c_void,
};

use windows::{
    core::{implement, ComObject, IUnknown, Interface, BOOL, GUID},
    Win32::{
        Foundation::E_NOINTERFACE,
        System::Com::{IClassFactory, IClassFactory_Impl},
        UI::TextServices::{
            ITfCompositionSink, ITfDisplayAttributeProvider, ITfKeyEventSink, ITfLangBarItem,
            ITfLangBarItemButton, ITfSource, ITfTextEditSink, ITfTextInputProcessor,
            ITfTextInputProcessorEx, ITfTextLayoutSink, ITfThreadMgrEventSink,
        },
    },
};

use anyhow::Result;

use super::{rewrite_bar::Bar, text_service::TextService, thread_bound::ThreadBound};

#[derive(Default)]
#[implement(
    IClassFactory,
    ITfTextInputProcessor,
    ITfTextInputProcessorEx,
    ITfKeyEventSink,
    ITfThreadMgrEventSink,
    ITfTextLayoutSink,
    ITfTextEditSink,
    ITfCompositionSink,
    ITfDisplayAttributeProvider,
    ITfLangBarItem,
    ITfLangBarItemButton,
    ITfSource,
    // 別のアパートからの呼び出しは、proxy で作ったスレッドへ送らせる
    Agile = false
)]
#[derive(Debug)]
pub struct TextServiceFactory {
    text_service: ThreadBound<RefCell<TextService>>,
    /// 言い換えの案の取り込みを待たせる区間の深さ。`text_service` を借りずに読めるように分ける
    pub rewrite_busy: ThreadBound<std::cell::Cell<u32>>,
    /// 選択の上のボタン。`text_service` を借りている最中の `OnEndEdit` でも触れるように分ける
    pub rewrite_bar: ThreadBound<RefCell<Bar>>,
}

impl IClassFactory_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn CreateInstance(
        &self,
        punkouter: windows::core::Ref<IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> Result<()> {
        let riid = unsafe { *riid };
        let ppvobject = unsafe { &mut *ppvobject };

        *ppvobject = std::ptr::null_mut();

        if !punkouter.is_null() {
            return Err(anyhow::Error::new(windows::core::Error::from_hresult(
                E_NOINTERFACE,
            )));
        }

        unsafe {
            *ppvobject = match riid {
                ITfTextInputProcessor::IID => {
                    std::mem::transmute::<ITfTextInputProcessor, *mut c_void>(
                        TextServiceFactory::create::<ITfTextInputProcessor>()?,
                    )
                }
                ITfTextInputProcessorEx::IID => {
                    std::mem::transmute::<ITfTextInputProcessorEx, *mut c_void>(
                        TextServiceFactory::create::<ITfTextInputProcessorEx>()?,
                    )
                }
                _ => {
                    return Err(anyhow::Error::new(windows::core::Error::from_hresult(
                        E_NOINTERFACE,
                    )))
                }
            };
        }

        Ok(())
    }

    // DllCanUnloadNow が常に S_FALSE を返すので、ロックの数は数えない
    fn LockServer(&self, _flock: BOOL) -> windows::core::Result<()> {
        Ok(())
    }
}

impl TextServiceFactory {
    pub fn create<I: Interface>() -> Result<I> {
        let factory = ComObject::new(Self::default());

        // 自分への参照 (`this`) は Activate で持ち、Deactivate で手放す。ここで持つと解放されない
        let this: ITfTextInputProcessor = factory.to_interface();

        Ok(this.cast::<I>()?)
    }

    pub fn borrow_mut(&self) -> Result<RefMut<'_, TextService>> {
        Ok(self.text_service.get()?.try_borrow_mut()?)
    }

    pub fn borrow(&self) -> Result<Ref<'_, TextService>> {
        Ok(self.text_service.get()?.try_borrow()?)
    }
}
