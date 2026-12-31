mod engine;
mod error_log;
mod extension;
mod globals;
mod guard;
mod macros;
mod register;
#[cfg(debug_assertions)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod trace;
#[cfg(debug_assertions)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tracing_chrome;
mod tsf;

#[cfg(not(debug_assertions))]
use jiff as _;

use std::ffi::c_void;

use globals::{DllModule, GUID_TEXT_SERVICE};
use register::{CLSIDMgr, CategoryMgr, ProfileMgr};
use tsf::factory::TextServiceFactory;
use windows::{
    core::{IUnknown, Interface as _, GUID, HRESULT},
    Win32::{
        Foundation::{
            CLASS_E_CLASSNOTAVAILABLE, E_INVALIDARG, E_NOINTERFACE, E_POINTER, HMODULE, S_FALSE,
            S_OK,
        },
        System::{Com::IClassFactory, Ole::SELFREG_E_CLASS, SystemServices::DLL_PROCESS_ATTACH},
    },
};

#[no_mangle]
pub extern "system" fn DllMain(
    hinst: HMODULE,
    fdw_reason: u32,
    _lpv_reserved: *mut c_void,
) -> bool {
    if fdw_reason == DLL_PROCESS_ATTACH {
        let result = DllModule::set(hinst);

        #[cfg(debug_assertions)]
        #[allow(clippy::unwrap_used)]
        std::thread::spawn(|| {
            trace::setup_logger().unwrap();
        });

        tracing::debug!("DllMain");

        check_err!(result, true, false)
    } else {
        true
    }
}

#[no_mangle]
/// # Safety
/// This function uses raw pointers
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    tracing::debug!("DllGetClassObject");
    guard::hresult(|| {
        if ppv.is_null() {
            return E_POINTER;
        }
        unsafe { *ppv = std::ptr::null_mut() };
        if rclsid.is_null() || riid.is_null() {
            return E_INVALIDARG;
        }
        let (rclsid, riid) = unsafe { (*rclsid, *riid) };

        if rclsid != GUID_TEXT_SERVICE {
            return CLASS_E_CLASSNOTAVAILABLE;
        }

        let raw = match riid {
            IClassFactory::IID => IClassFactory::from(TextServiceFactory::default()).into_raw(),
            IUnknown::IID => IUnknown::from(TextServiceFactory::default()).into_raw(),
            _ => return E_NOINTERFACE,
        };
        unsafe { *ppv = raw };
        S_OK
    })
}

#[no_mangle]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    tracing::debug!("DllRegisterServer");
    guard::hresult(|| {
        let result: anyhow::Result<()> = (|| {
            let dll_path = DllModule::get_path()?;

            ProfileMgr::register(&dll_path)?;
            CLSIDMgr::register(&dll_path)?;
            CategoryMgr::register()?;

            Ok(())
        })();

        check_err!(result, SELFREG_E_CLASS)
    })
}

#[no_mangle]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    tracing::debug!("DllUnregisterServer");
    guard::hresult(|| {
        let profile = ProfileMgr::unregister();
        let clsid = CLSIDMgr::unregister();
        let category = CategoryMgr::unregister();
        let result = profile.and(clsid).and(category);

        check_err!(result, SELFREG_E_CLASS)
    })
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}
