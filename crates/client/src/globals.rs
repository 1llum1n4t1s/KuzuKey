use std::sync::{Mutex, MutexGuard, OnceLock};

use anyhow::{Context, Result};

use windows::{
    core::GUID,
    Win32::{
        Foundation::{FALSE, HMODULE, MAX_PATH, TRUE},
        System::LibraryLoader::GetModuleFileNameW,
        UI::TextServices::{
            TF_ATTR_CONVERTED, TF_ATTR_TARGET_CONVERTED, TF_CT_NONE, TF_DA_COLOR, TF_DA_COLOR_0,
            TF_DISPLAYATTRIBUTE, TF_LS_SOLID,
        },
    },
};

pub const CLSID_PREFIX: &str = "CLSID\\";
pub const INPROC_SUFFIX: &str = "\\InProcServer32";

pub const SERVICE_NAME: &str = "KuzuKey";

// 2b442f5b-53a9-4687-bac6-1bc6037a4fdd
pub const GUID_TEXT_SERVICE: GUID = GUID::from_u128(0x2b442f5b_53a9_4687_bac6_1bc6037a4fdd);
// da1a381b-c650-4c35-8e18-372f0f0c9f5d
pub const GUID_PROFILE: GUID = GUID::from_u128(0xda1a381b_c650_4c35_8e18_372f0f0c9f5d);

// DisplayAttribute用のGUID
pub const GUID_DISPLAY_ATTRIBUTE: GUID = GUID::from_u128(0x06db73f8_77a0_46d3_b1f7_5a763143ec89);

// 文節変換の注目文節の表示属性
pub const GUID_DISPLAY_ATTRIBUTE_TARGET: GUID =
    GUID::from_u128(0x4edf16cd_0bdd_4446_a34d_2749470816a2);

// 文節変換の注目していない文節の表示属性
pub const GUID_DISPLAY_ATTRIBUTE_CONVERTED: GUID =
    GUID::from_u128(0x05e63b34_9a0b_461e_986a_4c5f3470a631);

// 候補一覧の UIElement の GUID
pub const GUID_CANDIDATE_LIST_UI_ELEMENT: GUID =
    GUID::from_u128(0xa0003475_c1b6_4f5a_af3a_332568b700de);

pub const DISPLAY_ATTRIBUTE: TF_DISPLAYATTRIBUTE = TF_DISPLAYATTRIBUTE {
    crText: TF_DA_COLOR {
        r#type: TF_CT_NONE,
        Anonymous: TF_DA_COLOR_0 { nIndex: 0 },
    },
    crBk: TF_DA_COLOR {
        r#type: TF_CT_NONE,
        Anonymous: TF_DA_COLOR_0 { nIndex: 0 },
    },
    lsStyle: TF_LS_SOLID,
    fBoldLine: FALSE,
    crLine: TF_DA_COLOR {
        r#type: TF_CT_NONE,
        Anonymous: TF_DA_COLOR_0 { nIndex: 0 },
    },
    bAttr: TF_ATTR_TARGET_CONVERTED,
};

/// 注目文節は太い下線にする
pub const DISPLAY_ATTRIBUTE_TARGET: TF_DISPLAYATTRIBUTE = TF_DISPLAYATTRIBUTE {
    fBoldLine: TRUE,
    ..DISPLAY_ATTRIBUTE
};

/// `bAttr` を見て描くアプリが、注目文節と区別できるようにする
pub const DISPLAY_ATTRIBUTE_CONVERTED: TF_DISPLAYATTRIBUTE = TF_DISPLAYATTRIBUTE {
    bAttr: TF_ATTR_CONVERTED,
    ..DISPLAY_ATTRIBUTE
};

// You can use any value for this cookie.
pub const TEXTSERVICE_LANGBARITEMSINK_COOKIE: u32 = 0;

pub static DLL_INSTANCE: OnceLock<Mutex<DllModule>> = OnceLock::new();

unsafe impl Sync for DllModule {}
unsafe impl Send for DllModule {}

#[derive(Debug)]
pub struct DllModule {
    pub hinst: Option<HMODULE>,
}

impl DllModule {
    pub fn new() -> Self {
        Self { hinst: None }
    }

    pub fn get() -> Result<MutexGuard<'static, DllModule>> {
        let instance = DLL_INSTANCE
            .get()
            .ok_or_else(|| anyhow::anyhow!("DllModule is not initialized"))?;
        // panic で poison になっても、中身（HMODULE だけ）は使える
        Ok(instance.lock().unwrap_or_else(|poisoned| {
            instance.clear_poison();
            poisoned.into_inner()
        }))
    }

    pub fn get_path() -> anyhow::Result<String> {
        let path = {
            let dll_instance = DllModule::get()?.hinst;

            let mut buffer: [u16; MAX_PATH as usize] = [0; MAX_PATH as usize];
            let length = unsafe {
                GetModuleFileNameW(
                    Some(dll_instance.context("Dll instance not found")?),
                    &mut buffer,
                )
            };

            String::from_utf16_lossy(buffer.get(..length as usize).unwrap_or(&buffer))
        };
        Ok(path)
    }
}
