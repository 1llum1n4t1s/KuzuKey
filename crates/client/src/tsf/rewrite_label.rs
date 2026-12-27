//! 「言い換え・翻訳」ボタンの文字。候補ウィンドウ・入力モードのポップと同じ「外観」のフォントで描く。
//!
//! GDI は woff2 を読めず、全アプリの中で大きなフォントを広げたくもないので、既定のフォント（IBM Plex Sans JP）は、
//! ボタンに出す字だけを抜き出したもの（作り方は docs/agents/candidate-window.md）を DLL に入れてある。
//! GDI の小さな文字は字形を画素に合わせて変えるので、大きく描いて縮め、WebView2 の文字に近づける。

use anyhow::{Context as _, Result};
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::{COLORREF, HANDLE, LPARAM, SIZE},
        Graphics::Gdi::{
            AddFontMemResourceEx, CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC,
            DeleteObject, EnumFontFamiliesExW, GdiFlush, GetTextExtentPoint32W, GetTextMetricsW,
            RemoveFontMemResourceEx, SelectObject, SetBkMode, SetTextColor, TextOutW,
            ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
            DEFAULT_CHARSET, DIB_RGB_COLORS, FF_DONTCARE, FW_BOLD, FW_NORMAL, HBITMAP, HDC, HFONT,
            LOGFONTW, OUT_DEFAULT_PRECIS, TEXTMETRICW, TRANSPARENT,
        },
    },
};

const BUNDLED_FAMILY: &str = "KuzuKey Button";
const REGULAR: &[u8] = include_bytes!("../../fonts/KuzuKeyButton-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../../fonts/KuzuKeyButton-Bold.ttf");
/// 縦横それぞれ、この倍率で描いてから縮める
const OVERSAMPLE: i32 = 4;
/// Chromium（Skia）が、文字の色の明るさに合わせて縁の濃さを直すときの値。実際の描画と比べて合わせた
const CONTRAST: f32 = 0.5;
const GAMMA: f32 = 1.8;

/// 「外観」のフォント。`family` が空なら、同梱のフォント。
#[derive(Debug, Clone, Default)]
pub struct Font {
    pub family: String,
    pub bold: bool,
}

/// 1 行の文字の、画素ごとの濃さ（0〜1）。
pub struct Label {
    pub width: i32,
    pub height: i32,
    coverage: Vec<f32>,
}

impl Label {
    /// `pixels`（1 行が `stride` 個の `0x00RRGGBB`）の `(left, top)` に、`color` で重ねる。
    pub fn paint(&self, pixels: &mut [u32], stride: i32, (left, top): (i32, i32), color: u32) {
        let source = luminance(color);
        let rows = self.coverage.chunks(self.width.max(1) as usize);
        for (row, y) in rows.zip(top..) {
            for (coverage, x) in row.iter().zip(left..) {
                if y < 0 || !(0..stride).contains(&x) {
                    continue;
                }
                if let Some(pixel) = pixels.get_mut((y * stride + x) as usize) {
                    *pixel = mix(*pixel, color, adjust(*coverage, source));
                }
            }
        }
    }
}

/// 色の明るさ（0〜1）。
fn luminance(color: u32) -> f32 {
    let linear = [(16, 0.2126), (8, 0.7152), (0, 0.0722)]
        .into_iter()
        .map(|(shift, weight)| ((color >> shift & 0xFF) as f32 / 255.0).powf(GAMMA) * weight)
        .sum::<f32>();
    linear.powf(1.0 / GAMMA)
}

/// 明るさ `source` の文字の濃さを、Skia と同じ式で直す（暗い文字は薄く、明るい文字は濃くなる）。
fn adjust(raw: f32, source: f32) -> f32 {
    let under = 1.0 - source;
    let (source_linear, under_linear) = (source.powf(GAMMA), under.powf(GAMMA));
    let coverage = raw + (1.0 - raw) * CONTRAST * under_linear * raw;
    let difference = source - under;
    if difference.abs() < 1.0 / 256.0 {
        return coverage;
    }
    let mixed = source_linear * coverage + under_linear * (1.0 - coverage);
    ((mixed.powf(1.0 / GAMMA) - under) / difference).clamp(0.0, 1.0)
}

fn mix(from: u32, to: u32, amount: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |color, shift| {
        let channel = |color: u32| (color >> shift & 0xFF) as f32;
        let mixed = channel(from) + (channel(to) - channel(from)) * amount;
        color | (mixed.round() as u32) << shift
    })
}

/// 作った順と逆に片付ける、描くための道具。
struct Tools {
    dc: HDC,
    font: Option<HFONT>,
    bitmap: Option<HBITMAP>,
    memory_font: HANDLE,
}

impl Drop for Tools {
    fn drop(&mut self) {
        // SAFETY: `rasterize` が作ったもので、ほかでは使っていない
        unsafe {
            let _ = DeleteDC(self.dc);
            if let Some(bitmap) = self.bitmap {
                let _ = DeleteObject(bitmap.into());
            }
            if let Some(font) = self.font {
                let _ = DeleteObject(font.into());
            }
            if !self.memory_font.is_invalid() {
                let _ = RemoveFontMemResourceEx(self.memory_font);
            }
        }
    }
}

/// この名前のフォントが Windows に入っているか。
fn is_installed(dc: HDC, family: &str) -> bool {
    unsafe extern "system" fn found(
        _: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        found: LPARAM,
    ) -> i32 {
        // SAFETY: `is_installed` が渡した、呼び出しの間だけ使う参照
        unsafe { *(found.0 as *mut bool) = true };
        0
    }
    let mut font = LOGFONTW {
        lfCharSet: DEFAULT_CHARSET,
        ..Default::default()
    };
    let name = family.encode_utf16().collect::<Vec<_>>();
    // 終端の分を残す。GDI の名前の上限より長ければ、選べない
    if name.is_empty() || name.len() >= font.lfFaceName.len() {
        return false;
    }
    for (to, from) in font.lfFaceName.iter_mut().zip(name) {
        *to = from;
    }
    let mut installed = false;
    unsafe {
        EnumFontFamiliesExW(
            dc,
            &font,
            Some(found),
            LPARAM(std::ptr::from_mut(&mut installed) as isize),
            0,
        );
    }
    installed
}

/// `text` を `size`（DIP）の文字で描く。
pub fn rasterize(text: &str, font: &Font, size: i32, dpi: u32) -> Result<Label> {
    let mut tools = Tools {
        dc: unsafe { CreateCompatibleDC(None) },
        font: None,
        bitmap: None,
        memory_font: HANDLE::default(),
    };
    anyhow::ensure!(!tools.dc.is_invalid(), "Failed to create a device context");
    let family = if is_installed(tools.dc, &font.family) {
        HSTRING::from(&font.family)
    } else {
        let data = if font.bold { BOLD } else { REGULAR };
        // 使えなければ（アプリがフォントの読み込みを禁じているなど）、Windows のフォントで描く
        let mut count = 0;
        tools.memory_font = unsafe {
            AddFontMemResourceEx(
                data.as_ptr().cast(),
                data.len() as u32,
                None,
                std::ptr::from_mut(&mut count),
            )
        };
        HSTRING::from(if tools.memory_font.is_invalid() {
            "Yu Gothic UI"
        } else {
            BUNDLED_FAMILY
        })
    };
    let weight = if font.bold { FW_BOLD } else { FW_NORMAL };
    let handle = unsafe {
        CreateFontW(
            -(size * OVERSAMPLE * dpi as i32 / 96),
            0,
            0,
            0,
            weight.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            FF_DONTCARE.0 as u32,
            &family,
        )
    };
    tools.font = Some(handle);
    let text = text.encode_utf16().collect::<Vec<_>>();
    let mut extent = SIZE::default();
    let mut metrics = TEXTMETRICW::default();
    unsafe {
        SelectObject(tools.dc, handle.into());
        GetTextExtentPoint32W(tools.dc, &text, &mut extent).ok()?;
        GetTextMetricsW(tools.dc, &mut metrics).ok()?;
    }
    // 縮めたときに、文字の基準線が画素の境目に来るようにする（WebView2 と同じ。ずれると横線がぼやける）
    let top = (-metrics.tmAscent).rem_euclid(OVERSAMPLE);
    let (width, height) = (
        (extent.cx + OVERSAMPLE - 1) / OVERSAMPLE,
        (top + extent.cy + OVERSAMPLE - 1) / OVERSAMPLE,
    );
    anyhow::ensure!(
        (1..=2000).contains(&width) && (1..=500).contains(&height),
        "Unexpected size of the text"
    );

    let (large_width, large_height) = (width * OVERSAMPLE, height * OVERSAMPLE);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: large_width,
            // 負なら、上の行から並ぶ
            biHeight: -large_height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let bitmap = unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }
        .context("Failed to create the image of the text")?;
    tools.bitmap = Some(bitmap);
    anyhow::ensure!(!bits.is_null(), "Failed to prepare the image of the text");
    // SAFETY: `bits` は 32 ビットの画素が並ぶ領域で、`tools` が生きている間は有効。黒で始まる。
    // 読む前に、溜まっている描画を `GdiFlush` で終わらせる
    let large = unsafe {
        SelectObject(tools.dc, bitmap.into());
        SetBkMode(tools.dc, TRANSPARENT);
        SetTextColor(tools.dc, COLORREF(0x00FF_FFFF));
        TextOutW(tools.dc, 0, top, &text).ok()?;
        let _ = GdiFlush();
        std::slice::from_raw_parts(bits.cast::<u32>(), (large_width * large_height) as usize)
    };
    let mut coverage = vec![0.0; (width * height) as usize];
    for (row, y) in large.chunks(large_width as usize).zip(0..) {
        for (pixel, x) in row.iter().zip(0..) {
            if let Some(sum) = coverage.get_mut((y / OVERSAMPLE * width + x / OVERSAMPLE) as usize)
            {
                *sum += (pixel & 0xFF) as f32;
            }
        }
    }
    let full = 255.0 * (OVERSAMPLE * OVERSAMPLE) as f32;
    for coverage in &mut coverage {
        *coverage /= full;
    }
    Ok(Label {
        width,
        height,
        coverage,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_font_falls_back_to_the_bundled_one() {
        let draw = |family: &str, bold| {
            let font = Font {
                family: family.to_string(),
                bold,
            };
            let label = rasterize("言い換え", &font, 14, 96).unwrap();
            (label.width, label.coverage.iter().sum::<f32>())
        };
        let regular = draw("", false);
        // 全角 4 字の幅
        assert_eq!(regular.0, 56);
        assert_eq!(draw("KuzuKey No Such Font", false), regular);
        assert!(draw("", true).1 > regular.1 * 1.1);
    }

    /// 同梱のフォントには使う字しか入っていないので、文言を変えたら作り直す。
    #[test]
    fn the_bundled_fonts_have_every_letter() {
        use shared::KeyConfig;
        let keys = ["ctrl-henkan", "ctrl-shift-space"].map(|key| {
            crate::engine::keymap::rewrite_key_label(&KeyConfig {
                rewrite: key.to_string(),
                ..KeyConfig::default()
            })
            .unwrap()
        });
        for data in [REGULAR, BOLD] {
            let letters = letters(data);
            for text in [super::super::rewrite_bar::LABEL].into_iter().chain(keys) {
                for letter in text.encode_utf16() {
                    assert!(letters.contains(&letter), "{letter:#x}");
                }
            }
        }
    }

    /// `cmap` の形式 4 に載っている字。
    fn letters(font: &[u8]) -> Vec<u16> {
        let short = |at: usize| u16::from_be_bytes([font[at], font[at + 1]]);
        let long = |at: usize| (usize::from(short(at)) << 16) + usize::from(short(at + 2));
        let table = (0..usize::from(short(4)))
            .map(|index| 12 + index * 16)
            .find(|at| &font[*at..*at + 4] == b"cmap")
            .map(|at| long(at + 8))
            .unwrap();
        let format4 = (0..usize::from(short(table + 2)))
            .map(|index| table + long(table + 4 + index * 8 + 4))
            .find(|at| short(*at) == 4)
            .unwrap();
        let double = usize::from(short(format4 + 6));
        (0..double / 2)
            .flat_map(|index| {
                let end = short(format4 + 14 + index * 2);
                let start = short(format4 + 16 + double + index * 2);
                start..=end
            })
            .collect()
    }
}
