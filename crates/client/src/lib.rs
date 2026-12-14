mod engine;
mod extension;
mod globals;
mod macros;
mod register;
// ログは debug ビルドだけで出す
#[cfg(debug_assertions)]
mod trace;
#[cfg(debug_assertions)]
mod tracing_chrome;
mod tsf;

// ログだけが使う依存。release で未使用の依存として警告させない
#[cfg(not(debug_assertions))]
use {chrono as _, tracing_subscriber as _};

use std::{ffi::c_void, sync::Mutex};

use globals::{DllModule, DLL_INSTANCE, GUID_TEXT_SERVICE};
use register::{CLSIDMgr, CategoryMgr, ProfileMgr};
use tsf::factory::TextServiceFactory;
use windows::{
    core::{IUnknown, Interface as _, GUID, HRESULT},
    Win32::{
        Foundation::{CLASS_E_CLASSNOTAVAILABLE, E_UNEXPECTED, HMODULE, S_FALSE},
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
        return true;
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

    let result: anyhow::Result<()> = (|| {
        let rclsid = unsafe { *rclsid };
        let riid = unsafe { *riid };
        let ppv = unsafe { &mut *ppv };

        if rclsid != GUID_TEXT_SERVICE {
            return Err(anyhow::anyhow!(CLASS_E_CLASSNOTAVAILABLE));
        }

        if riid != IClassFactory::IID {
            return Err(anyhow::anyhow!(E_UNEXPECTED));
        }

        *ppv = match riid {
            IUnknown::IID => std::mem::transmute::<IUnknown, *mut c_void>(IUnknown::from(
                TextServiceFactory::default(),
            )),
            IClassFactory::IID => std::mem::transmute::<IClassFactory, *mut c_void>(
                IClassFactory::from(TextServiceFactory::default()),
            ),
            _ => return Err(anyhow::anyhow!(E_UNEXPECTED)),
        };
        Ok(())
    })();

    check_err!(result)
}

#[no_mangle]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    // Register the CLSID of the TextService
    // Called when the DLL is registered using regsvr32
    tracing::debug!("DllRegisterServer");

    let result: anyhow::Result<()> = (|| {
        let dll_path = DllModule::get_path()?;

        ProfileMgr::register(&dll_path)?;
        CLSIDMgr::register(&dll_path)?;
        CategoryMgr::register()?;

        Ok(())
    })();

    // to show the error, SELFREG_E_CLASS is needed
    check_err!(result, SELFREG_E_CLASS)
}

#[no_mangle]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    // Unregister the CLSID of the TextService
    // Called when the DLL is unregistered using regsvr32
    tracing::debug!("DllUnregisterServer");

    // 途中で失敗しても残りの登録は消し、最初のエラーを返す
    let profile = ProfileMgr::unregister();
    let clsid = CLSIDMgr::unregister();
    let category = CategoryMgr::unregister();
    let result = profile.and(clsid).and(category);

    check_err!(result, SELFREG_E_CLASS)
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    // COM オブジェクトがすべて解放されたかは数えていないので、DLL は外させない
    S_FALSE
}
