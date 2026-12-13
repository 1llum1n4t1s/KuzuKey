//! 設定アプリのフォント選択のための、システムのフォント一覧と、同梱フォントの読み出し。

use std::path::PathBuf;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::BOOL;
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, IDWriteLocalizedStrings,
    DWRITE_FACTORY_TYPE_SHARED,
};

/// 同梱フォントのうち、設定アプリが読んでよいファイル名（`ui.exe` が配信するものと同じ）。
const BUNDLED_FONTS: [&str; 2] = ["IBMPlexSansJP-Regular.woff2", "IBMPlexSansJP-Bold.woff2"];

fn localized(names: &IDWriteLocalizedStrings, locale: PCWSTR) -> Option<String> {
    let mut index = 0u32;
    let mut exists = BOOL(0);
    unsafe { names.FindLocaleName(locale, &mut index, &mut exists).ok()? };
    if !exists.as_bool() {
        return None;
    }
    let len = unsafe { names.GetStringLength(index).ok()? } as usize;
    let mut buffer = vec![0u16; len + 1];
    unsafe { names.GetString(index, &mut buffer).ok()? };
    buffer.truncate(len);
    String::from_utf16(&buffer).ok()
}

/// インストールされているフォントのファミリー名（英語名。無ければ先頭の名前）を、重複なく並べて返す。
pub fn system_font_families() -> Result<Vec<String>, String> {
    unsafe {
        let factory: IDWriteFactory =
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).map_err(|e| e.to_string())?;
        let mut collection: Option<IDWriteFontCollection> = None;
        factory
            .GetSystemFontCollection(&mut collection, false)
            .map_err(|e| e.to_string())?;
        let collection = collection.ok_or("システムのフォント一覧を取得できません")?;

        let mut families = Vec::new();
        for i in 0..collection.GetFontFamilyCount() {
            let Ok(family) = collection.GetFontFamily(i) else {
                continue;
            };
            let Ok(names) = family.GetFamilyNames() else {
                continue;
            };
            let name = localized(&names, w!("en-us")).or_else(|| {
                let len = names.GetStringLength(0).ok()? as usize;
                let mut buffer = vec![0u16; len + 1];
                names.GetString(0, &mut buffer).ok()?;
                buffer.truncate(len);
                String::from_utf16(&buffer).ok()
            });
            if let Some(name) = name {
                if !name.is_empty() {
                    families.push(name);
                }
            }
        }
        families.sort_by_key(|name| name.to_lowercase());
        families.dedup();
        Ok(families)
    }
}

/// インストーラーが `%APPDATA%\Kuzukey\fonts` に置いた同梱フォントの中身。
pub fn bundled_font(name: &str) -> Result<Vec<u8>, String> {
    if !BUNDLED_FONTS.contains(&name) {
        return Err("同梱していないフォントです".to_string());
    }
    let appdata = std::env::var_os("APPDATA").ok_or("APPDATA がありません")?;
    let path = PathBuf::from(appdata)
        .join("Kuzukey")
        .join("fonts")
        .join(name);
    std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_fonts_are_listed_without_duplicates() {
        let families = system_font_families().unwrap();
        assert!(!families.is_empty());
        let mut unique = families.clone();
        unique.dedup();
        assert_eq!(families, unique);
    }

    #[test]
    fn only_bundled_names_are_readable() {
        for name in [
            "../zenz.gguf",
            "settings.json",
            "IBMPlexSansJP-Thin.woff2",
            "",
        ] {
            assert!(bundled_font(name).is_err(), "{name}");
        }
    }
}
