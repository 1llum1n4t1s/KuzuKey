//! 「言い換え・翻訳」ボタンの配色。候補ウィンドウのテーマ（crates/ui の `palette.css`）に合わせる。
//!
//! 色の正本は `palette.css` で、ここには DLL の中で描くのに要る値だけを写す（ずれはテストで見つける）。

/// 1 つのテーマの色（`0xRRGGBB`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub surface: u32,
    pub label: u32,
    pub border: u32,
    /// マウスを重ねたときの面と文字
    pub accent: u32,
    pub on_accent: u32,
    /// 面とアクセントを左から右へ変える色。無ければ単色
    pub gradient: Option<Gradient>,
    /// 枠の太さ（DIP）
    pub frame: i32,
    /// 上の角と下の角の半径（DIP）
    pub radii: [i32; 2],
    /// 影の色と、不透明度（百分率）
    pub shadow: (u32, u32),
}

/// 左端・中央・右端の色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gradient {
    pub surface: [u32; 3],
    pub accent: [u32; 3],
}

const fn flat(
    [surface, label, border, accent, on_accent]: [u32; 5],
    shadow: (u32, u32),
) -> Palette {
    Palette {
        surface,
        label,
        border,
        accent,
        on_accent,
        gradient: None,
        frame: 1,
        radii: [12, 12],
        shadow,
    }
}

// この 2 つの枠は、半透明の色を面に重ねた結果
const LIGHT: Palette = flat([0xFFFFFF, 0x1D1D1F, 0xE6E6E6, 0x0071E3, 0xFFFFFF], (0, 20));
const DARK: Palette = flat([0x1C1C1E, 0xF5F5F7, 0x373739, 0x0A6CFF, 0xFFFFFF], (0, 55));

/// `theme` は `shared::THEMES` の名前。`auto` と知らない名前は、Windows の明暗（`dark`）で決める。
pub fn palette(theme: &str, dark: impl FnOnce() -> bool) -> Palette {
    match theme {
        "light" => LIGHT,
        "dark" => DARK,
        "onedark" => flat([0x282C34, 0xABB2BF, 0x3E4451, 0x61AFEF, 0x1B1F27], (0, 55)),
        "pastel-pink" => flat(
            [0xFFF8FB, 0x4A3440, 0xEAC1D3, 0xF7C5DA, 0x4A1F35],
            (0x963C64, 18),
        ),
        "pastel-blue" => flat(
            [0xF7FCFE, 0x24404F, 0xB8D8E8, 0xBCE3F4, 0x123A4F],
            (0x28648C, 18),
        ),
        "pastel-aurora" => Palette {
            gradient: Some(Gradient {
                surface: [0xF1FAFE, 0xFFFFFF, 0xFFF3F8],
                accent: [0xBDE5F5, 0xFFFFFF, 0xF7C5DA],
            }),
            ..flat(
                [0xFFFFFF, 0x34324A, 0xD0CBEC, 0xD6D0F3, 0x2C2544],
                (0x645096, 18),
            )
        },
        "xp" => Palette {
            frame: 3,
            radii: [8, 0],
            ..flat([0xFFFFFF, 0x000000, 0x0054E3, 0x316AC5, 0xFFFFFF], (0, 35))
        },
        _ if dark() => DARK,
        _ => LIGHT,
    }
}

/// 左端・中央・右端の色を `width` に並べたときの、`x` の色。
pub fn blend([left, middle, right]: [u32; 3], x: i32, width: i32) -> u32 {
    // 左右それぞれの半分の中の位置を、`width` を 1 とする割合で表す
    let doubled = x.saturating_mul(2);
    let (from, to, at) = if doubled < width {
        (left, middle, doubled)
    } else {
        (middle, right, doubled.saturating_sub(width))
    };
    let width = i64::from(width.max(1));
    let at = i64::from(at).clamp(0, width);
    [16, 8, 0].into_iter().fold(0, |color, shift| {
        let channel = |color: u32| i64::from(color >> shift & 0xFF);
        let mixed = (channel(from) * (width - at) + channel(to) * at) / width;
        color | (mixed as u32) << shift
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSS: &str = include_str!("../../../ui/src/palette.css");

    /// `theme` の `name` の値。明暗は `light-dark(明, 暗)` から取る。
    fn css(theme: &str, name: &str) -> Option<String> {
        let block = match theme {
            "light" | "dark" => CSS,
            _ => {
                CSS.split_once(&format!(".kz-preview[data-theme=\"{theme}\"] {{"))?
                    .1
            }
        };
        let block = block.split_once('}')?.0;
        let value = block
            .split_once(&format!("--kz-{name}: "))?
            .1
            .split_once(";")?
            .0;
        Some(match value.strip_prefix("light-dark(") {
            Some(pair) => {
                // 色の中にも「, 」があるので、暗い色の始まりで分ける
                let middle = pair.rfind(", rgba(").or_else(|| pair.rfind(", #"))?;
                let (light, dark) = (&pair[..middle], &pair[middle + 2..pair.len() - 1]);
                if theme == "dark" { dark } else { light }.to_string()
            }
            None => value.to_string(),
        })
    }

    fn hex(color: u32) -> String {
        format!("#{color:06X}")
    }

    #[test]
    fn every_theme_matches_the_palette_of_the_candidate_window() {
        for theme in shared::THEMES.into_iter().filter(|theme| *theme != "auto") {
            let colors = palette(theme, || unreachable!("{theme} is not defined"));
            let mut pairs = vec![
                ("surface", colors.surface),
                ("label", colors.label),
                ("accent", colors.accent),
                ("on-accent", colors.on_accent),
            ];
            // 「rgba(赤, 緑, 青, 不透明度)」の数値
            let rgba = |name| {
                let value = css(theme, name).unwrap();
                let numbers: Vec<f64> = value
                    .trim_start_matches("rgba(")
                    .trim_end_matches(')')
                    .split(", ")
                    .map(|number| number.parse().unwrap())
                    .collect();
                <[f64; 4]>::try_from(numbers).unwrap()
            };
            let bytes = |color: u32| [16, 8, 0].map(|shift| f64::from(color >> shift & 0xFF));
            if ["light", "dark"].contains(&theme) {
                let [red, green, blue, alpha] = rgba("hairline");
                for ((over, under), border) in [red, green, blue]
                    .into_iter()
                    .zip(bytes(colors.surface))
                    .zip(bytes(colors.border))
                {
                    let mixed = over * alpha + under * (1.0 - alpha);
                    assert!((mixed - border).abs() <= 0.51, "{theme} hairline");
                }
            } else {
                pairs.push(("hairline", colors.border));
            }
            let [red, green, blue] = bytes(colors.shadow.0);
            let alpha = f64::from(colors.shadow.1) / 100.0;
            assert_eq!(rgba("shadow"), [red, green, blue, alpha], "{theme} shadow");
            // 替えていないテーマは、先頭の既定値になる
            let shape = |name| css(theme, name).or_else(|| css("light", name)).unwrap();
            assert_eq!(shape("frame"), format!("{}px", colors.frame), "{theme}");
            let radius = match colors.radii {
                [top, bottom] if top == bottom => format!("{top}px"),
                [top, bottom] => format!("{top}px {top}px {bottom} {bottom}"),
            };
            assert_eq!(shape("radius"), radius, "{theme}");
            for (name, color) in pairs {
                assert_eq!(
                    css(theme, name).as_deref(),
                    Some(&*hex(color)),
                    "{theme} {name}"
                );
            }
            if let Some(gradient) = colors.gradient {
                for (name, stops) in [
                    ("surface-image", gradient.surface),
                    ("accent-image", gradient.accent),
                ] {
                    let image = css(theme, name).unwrap();
                    let [left, middle, right] = stops.map(hex);
                    assert!(
                        image.ends_with(&format!("{left}, {middle} 50%, {right})")),
                        "{theme} {name}"
                    );
                }
            }
        }
    }

    #[test]
    fn blend_reaches_every_stop() {
        let stops = [0xBDE5F5, 0xD6D0F3, 0xF7C5DA];
        assert_eq!(blend(stops, 0, 100), stops[0]);
        assert_eq!(blend(stops, 50, 100), stops[1]);
        assert_eq!(blend(stops, 100, 100), stops[2]);
        assert_eq!(blend(stops, 0, 0), stops[1]);
    }

    #[test]
    fn auto_and_unknown_themes_follow_windows() {
        for theme in ["auto", "", "neon"] {
            assert_eq!(palette(theme, || true), DARK);
            assert_eq!(palette(theme, || false), LIGHT);
        }
    }
}
