use std::sync::{
    atomic::{AtomicUsize, Ordering::Relaxed},
    Mutex, MutexGuard, PoisonError,
};
use windows::{
    core::{implement, BSTR, GUID},
    Win32::{
        Foundation::{E_INVALIDARG, S_FALSE},
        UI::TextServices::{
            IEnumTfDisplayAttributeInfo, IEnumTfDisplayAttributeInfo_Impl, ITfDisplayAttributeInfo,
            ITfDisplayAttributeInfo_Impl, ITfDisplayAttributeProvider_Impl, TF_DISPLAYATTRIBUTE,
        },
    },
};

use anyhow::Result;

use crate::globals::{
    DISPLAY_ATTRIBUTE, DISPLAY_ATTRIBUTE_CONVERTED, DISPLAY_ATTRIBUTE_TARGET,
    GUID_DISPLAY_ATTRIBUTE, GUID_DISPLAY_ATTRIBUTE_CONVERTED, GUID_DISPLAY_ATTRIBUTE_TARGET,
};

use super::factory::TextServiceFactory_Impl;

// class for display attribute (color, bold, underline, etc.)
impl ITfDisplayAttributeProvider_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn EnumDisplayAttributeInfo(&self) -> windows::core::Result<IEnumTfDisplayAttributeInfo> {
        let enum_info = EnumDisplayAttributeInfo::new();
        Ok(enum_info.into())
    }

    // 引数の誤りは `E_INVALIDARG` で返すので、`macros::anyhow` を通さない
    fn GetDisplayAttributeInfo(
        &self,
        guid: *const windows_core::GUID,
    ) -> windows::core::Result<ITfDisplayAttributeInfo> {
        crate::guard::result(|| display_attribute_info(guid))
    }
}

fn display_attribute_info(guid: *const GUID) -> windows::core::Result<ITfDisplayAttributeInfo> {
    // SAFETY: NULL でなければ、呼び出し側の GUID を指す
    let guid = unsafe { guid.as_ref() }.ok_or(E_INVALIDARG)?;
    EnumDisplayAttributeInfo::new()
        .attributes
        .into_iter()
        .find(|attribute| attribute.guid == *guid)
        .map(Into::into)
        .ok_or_else(|| E_INVALIDARG.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_an_unknown_display_attribute() {
        let code = |guid: *const GUID| {
            display_attribute_info(guid)
                .map(drop)
                .map_err(|error| error.code())
        };
        assert_eq!(code(&GUID_DISPLAY_ATTRIBUTE), Ok(()));
        assert_eq!(code(&GUID::zeroed()), Err(E_INVALIDARG));
        assert_eq!(code(std::ptr::null()), Err(E_INVALIDARG));
    }
}

#[implement(ITfDisplayAttributeInfo, Agile = false)]
pub struct DisplayAttributeInfo {
    pub guid: GUID,
    attribute: Mutex<TF_DISPLAYATTRIBUTE>,
    attribute_backup: TF_DISPLAYATTRIBUTE,
}

impl DisplayAttributeInfo {
    pub fn new(guid: GUID, attribute: TF_DISPLAYATTRIBUTE) -> Self {
        DisplayAttributeInfo {
            guid,
            attribute: Mutex::new(attribute),
            attribute_backup: attribute,
        }
    }

    fn attribute(&self) -> MutexGuard<'_, TF_DISPLAYATTRIBUTE> {
        // 値をコピーするだけなので、poison されていても中身はそのまま使える
        self.attribute
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Clone for DisplayAttributeInfo {
    fn clone(&self) -> Self {
        DisplayAttributeInfo {
            guid: self.guid,
            attribute: Mutex::new(*self.attribute()),
            attribute_backup: self.attribute_backup,
        }
    }
}

impl ITfDisplayAttributeInfo_Impl for DisplayAttributeInfo_Impl {
    #[macros::anyhow]
    fn GetAttributeInfo(&self, pda: *mut TF_DISPLAYATTRIBUTE) -> Result<()> {
        unsafe {
            *pda = *self.attribute();
        }
        Ok(())
    }

    #[macros::anyhow]
    fn GetGUID(&self) -> Result<GUID> {
        Ok(self.guid)
    }

    #[macros::anyhow]
    fn Reset(&self) -> Result<()> {
        *self.attribute() = self.attribute_backup;
        Ok(())
    }

    #[macros::anyhow]
    fn GetDescription(&self) -> Result<BSTR> {
        Ok(BSTR::default())
    }

    #[macros::anyhow]
    fn SetAttributeInfo(&self, pda: *const TF_DISPLAYATTRIBUTE) -> Result<()> {
        unsafe {
            *self.attribute() = *pda;
        }
        Ok(())
    }
}

#[implement(IEnumTfDisplayAttributeInfo, Agile = false)]
pub struct EnumDisplayAttributeInfo {
    pub attributes: Vec<DisplayAttributeInfo>,
    index: AtomicUsize,
}

#[allow(clippy::new_without_default)]
impl EnumDisplayAttributeInfo {
    pub fn new() -> Self {
        let attributes = vec![
            DisplayAttributeInfo::new(GUID_DISPLAY_ATTRIBUTE, DISPLAY_ATTRIBUTE),
            DisplayAttributeInfo::new(GUID_DISPLAY_ATTRIBUTE_TARGET, DISPLAY_ATTRIBUTE_TARGET),
            DisplayAttributeInfo::new(
                GUID_DISPLAY_ATTRIBUTE_CONVERTED,
                DISPLAY_ATTRIBUTE_CONVERTED,
            ),
        ];

        EnumDisplayAttributeInfo {
            attributes,
            index: AtomicUsize::new(0),
        }
    }
}

impl IEnumTfDisplayAttributeInfo_Impl for EnumDisplayAttributeInfo_Impl {
    #[macros::anyhow]
    fn Clone(&self) -> Result<IEnumTfDisplayAttributeInfo> {
        let clone = EnumDisplayAttributeInfo::new();
        clone.index.store(self.index.load(Relaxed), Relaxed);
        Ok(clone.into())
    }

    // `Next` と `Skip` は足りないときに S_FALSE を返すので、`macros::anyhow` を通さない
    fn Next(
        &self,
        ulcount: u32,
        rginfo: *mut Option<ITfDisplayAttributeInfo>,
        pcfetched: *mut u32,
    ) -> windows::core::Result<()> {
        crate::guard::result(|| {
            if rginfo.is_null() {
                return Err(E_INVALIDARG.into());
            }

            let mut fetched = 0;
            let mut index = self.index.load(Relaxed);

            while fetched < ulcount {
                let Some(attribute) = self.attributes.get(index).cloned() else {
                    break;
                };
                // SAFETY: 呼び出し側の配列は `ulcount` 個ぶんある。中身は未初期化なので drop せずに書く
                unsafe {
                    rginfo.add(fetched as usize).write(Some(attribute.into()));
                }
                fetched += 1;
                index += 1;
            }

            self.index.store(index, Relaxed);
            if !pcfetched.is_null() {
                // SAFETY: NULL でないことを確かめた
                unsafe { pcfetched.write(fetched) };
            }

            if fetched < ulcount {
                return Err(S_FALSE.into());
            }
            Ok(())
        })
    }

    #[macros::anyhow]
    fn Reset(&self) -> Result<()> {
        self.index.store(0, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    fn Skip(&self, ulcount: u32) -> windows::core::Result<()> {
        let index = self.index.load(Relaxed);
        let remaining = self.attributes.len().saturating_sub(index);
        let skipped = remaining.min(ulcount as usize);
        self.index.store(index + skipped, Relaxed);
        if skipped < ulcount as usize {
            return Err(S_FALSE.into());
        }
        Ok(())
    }
}
