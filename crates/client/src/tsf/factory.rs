use std::{
    cell::{Ref, RefCell, RefMut},
    ffi::c_void,
};

use windows::{
    core::{implement, ComObject, IUnknown, Interface, BOOL, GUID},
    Win32::{
        Foundation::{CLASS_E_NOAGGREGATION, E_INVALIDARG, E_POINTER},
        System::Com::{IClassFactory, IClassFactory_Impl},
        UI::TextServices::{
            ITfCompositionSink, ITfDisplayAttributeProvider, ITfKeyEventSink, ITfLangBarItem,
            ITfLangBarItemButton, ITfSource, ITfTextEditSink, ITfTextInputProcessor,
            ITfTextInputProcessorEx, ITfTextLayoutSink, ITfThreadMgrEventSink,
        },
    },
};

use anyhow::Result;

use crate::guard;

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
    fn CreateInstance(
        &self,
        punkouter: windows::core::Ref<IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        guard::result(|| {
            if ppvobject.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe { *ppvobject = std::ptr::null_mut() };
            if riid.is_null() {
                return Err(E_INVALIDARG.into());
            }
            if !punkouter.is_null() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }

            let service: ITfTextInputProcessor =
                ComObject::new(TextServiceFactory::default()).to_interface();
            unsafe { service.query(riid, ppvobject) }.ok()
        })
    }

    fn LockServer(&self, _flock: BOOL) -> windows::core::Result<()> {
        Ok(())
    }
}

impl TextServiceFactory {
    pub fn borrow_mut(&self) -> Result<RefMut<'_, TextService>> {
        Ok(self.text_service.get()?.try_borrow_mut()?)
    }

    pub fn borrow(&self) -> Result<Ref<'_, TextService>> {
        Ok(self.text_service.get()?.try_borrow()?)
    }
}

#[cfg(test)]
mod tests {
    use windows::{
        core::HRESULT,
        Win32::Foundation::{E_NOINTERFACE, S_OK},
    };

    use super::*;

    /// 戻り値と、書き込まれたポインタが null でないか。
    fn create_instance(outer: Option<&IUnknown>, iid: GUID) -> (HRESULT, bool) {
        let factory: IClassFactory = ComObject::new(TextServiceFactory::default()).to_interface();
        let mut out = std::ptr::dangling_mut::<c_void>();
        let outer = outer.map_or(std::ptr::null_mut(), Interface::as_raw);
        let result = unsafe {
            (Interface::vtable(&factory).CreateInstance)(factory.as_raw(), outer, &iid, &mut out)
        };
        let created = !out.is_null();
        if result.is_ok() && created {
            drop(unsafe { IUnknown::from_raw(out) });
        }
        (result, created)
    }

    #[test]
    fn creates_the_text_service_for_the_interfaces_it_has() {
        for iid in [
            IUnknown::IID,
            ITfTextInputProcessor::IID,
            ITfTextInputProcessorEx::IID,
            ITfDisplayAttributeProvider::IID,
        ] {
            assert_eq!(create_instance(None, iid), (S_OK, true), "{iid:?}");
        }
        assert_eq!(
            create_instance(None, GUID::from_u128(1)),
            (E_NOINTERFACE, false)
        );
        let outer: IUnknown = ComObject::new(TextServiceFactory::default()).to_interface();
        assert_eq!(
            create_instance(Some(&outer), IUnknown::IID),
            (CLASS_E_NOAGGREGATION, false)
        );
    }
}
