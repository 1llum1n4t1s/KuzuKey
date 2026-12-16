mod engine;
mod error_log;
mod extension;
mod globals;
mod guard;
mod macros;
mod register;
// 開発用の詳しいログは debug ビルドだけで出す（配布版に残すのは `error_log`）
// 開発用のログなので、panic しうる書き方を許す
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

// ログだけが使う依存。release で未使用の依存として警告させない
#[cfg(not(debug_assertions))]
use chrono as _;

use std::{ffi::c_void, sync::Mutex};

use globals::{DllModule, DLL_INSTANCE, GUID_TEXT_SERVICE};
use register::{CLSIDMgr, CategoryMgr, ProfileMgr};
use tsf::factory::TextServiceFactory;
use windows::{
    core::{IUnknown, Interface as _, GUID, HRESULT},
    Win32::{
        Foundation::{
            CLASS_E_CLASSNOTAVAILABLE, E_INVALIDARG, E_NOINTERFACE, E_POINTER, HMODULE, S_FALSE,
            S_OK,
        },
        System::{
            Com::IClassFactory,
            Ole::SELFREG_E_CLASS,
            SystemServices::{DLL_PROCESS_ATTACH, DLL_PROCESS_DETACH},
        },
    },
};
// -- Dll Export Functions --
// The IME DLL needs to implement the following four functions to operate as a COM server.

#[no_mangle]
pub extern "system" fn DllMain(
    hinst: HMODULE,
    fdw_reason: u32,
    _lpv_reserved: *mut c_void,
) -> bool {
    if fdw_reason == DLL_PROCESS_ATTACH {
        let result: anyhow::Result<()> = (|| {
            let mut dll_instance = DllModule::new();
            dll_instance.hinst = Some(hinst);
            DLL_INSTANCE
                .set(Mutex::new(dll_instance))
                .map_err(|e| anyhow::anyhow!(format!("{:?}", e)))?;
            Ok(())
        })();

        // use unwrap only in this function
        #[cfg(debug_assertions)]
        #[allow(clippy::unwrap_used)]
        std::thread::spawn(|| {
            trace::setup_logger().unwrap();
        });

        tracing::debug!("DllMain");

        check_err!(result, true, false)
    } else if fdw_reason == DLL_PROCESS_DETACH {
        tracing::debug!("DLL_PROCESS_DETACH");

        let result: anyhow::Result<()> = (|| {
            DllModule::get()?.hinst = None;
            Ok(())
        })();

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
    // Return a class factory to obtain the tsf TextService
    // This function will be called only once when applications request the TextService
    // So, You have to reopen the application to apply the changes in the TextService
    // https://zenn.dev/link/comments/d918e46723da80
    tracing::debug!("DllGetClassObject");
    guard::hresult(|| {
        // COM の契約: 失敗したときは *ppv を NULL にして、失敗の HRESULT を返す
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

        // IClassFactory と IUnknown のどちらにも、同じファクトリーで応える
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
    // Register the CLSID of the TextService
    // Called when the DLL is registered using regsvr32
    tracing::debug!("DllRegisterServer");
    guard::hresult(|| {
        let result: anyhow::Result<()> = (|| {
            let dll_path = DllModule::get_path()?;

            ProfileMgr::register(&dll_path)?;
            CLSIDMgr::register(&dll_path)?;
            CategoryMgr::register()?;

            Ok(())
        })();

        // to show the error, SELFREG_E_CLASS is needed
        check_err!(result, SELFREG_E_CLASS)
    })
}

#[no_mangle]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    // Unregister the CLSID of the TextService
    // Called when the DLL is unregistered using regsvr32
    tracing::debug!("DllUnregisterServer");
    guard::hresult(|| {
        // 途中で失敗しても残りの登録は消し、最初のエラーを返す
        let profile = ProfileMgr::unregister();
        let clsid = CLSIDMgr::unregister();
        let category = CategoryMgr::unregister();
        let result = profile.and(clsid).and(category);

        check_err!(result, SELFREG_E_CLASS)
    })
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    // COM オブジェクトがすべて解放されたかは数えていないので、DLL は外させない
    S_FALSE
}
