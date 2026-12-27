//! 「言い換え・翻訳」ボタンの形。入力モードのポップ（crates/ui の `base.css`）と同じ角丸・枠・影を、画素ごとに作る。
//!
//! Windows の角丸は約 4 px か 8 px しか選べないので、縁をなめらかにした画像を半透明の窓に渡す。

/// 影の下へのずれと、ぼかしの標準偏差（DIP）。`base.css` の `drop-shadow(0 2px 5px)` に当たる
pub const SHADOW_OFFSET: f32 = 2.0;
pub const SHADOW_SIGMA: f32 = 2.5;

/// 長さは物理 px、色は `0xRRGGBB`。
pub struct Shape {
    /// ボタンの大きさ（影の余白を含まない）
    pub width: i32,
    pub height: i32,
    /// 影のための、四方の余白
    pub margin: i32,
    /// 上の角と下の角の半径
    pub radii: [f32; 2],
    pub frame: f32,
    pub border: u32,
    pub shadow: u32,
    pub shadow_alpha: f32,
    /// 1 DIP の長さ
    pub scale: f32,
}

/// 点（中心からの位置）から角丸の四角の縁までの距離。中なら負。
fn distance(x: f32, y: f32, half: (f32, f32), radii: [f32; 2]) -> f32 {
    let [top, bottom] = radii;
    let radius = if y < 0.0 { top } else { bottom }.clamp(0.0, half.0.min(half.1));
    let across = x.abs() - half.0 + radius;
    let down = y.abs() - half.1 + radius;
    across.max(0.0).hypot(down.max(0.0)) + across.max(down).min(0.0) - radius
}

fn channels(color: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| (color >> shift & 0xFF) as f32)
}

/// `pixels`（余白を含む、上から下への `0x00RRGGBB`）に描いた面と文字を角丸で切り抜き、枠と影を足して、
/// 不透明度を掛けた `0xAARRGGBB` にする。
pub fn compose(pixels: &mut [u32], shape: &Shape) {
    let stride = shape.width + shape.margin * 2;
    let half = (shape.width as f32 / 2.0, shape.height as f32 / 2.0);
    let inner = (half.0 - shape.frame, half.1 - shape.frame);
    let inner_radii = shape.radii.map(|radius| (radius - shape.frame).max(0.0));
    let border = channels(shape.border);
    let shadow = channels(shape.shadow);
    let rows = pixels.chunks_mut(stride.max(1) as usize);
    for (row, y) in rows.zip(0..) {
        for (pixel, x) in row.iter_mut().zip(0..stride) {
            let across = (x - shape.margin) as f32 + 0.5 - half.0;
            let down = (y - shape.margin) as f32 + 0.5 - half.1;
            let covered = (0.5 - distance(across, down, half, shape.radii)).clamp(0.0, 1.0);
            let filled = (0.5 - distance(across, down, inner, inner_radii)).clamp(0.0, 1.0);
            let below = down - SHADOW_OFFSET * shape.scale;
            // ガウスぼかしの縁を、形の近いロジスティック関数で表す
            let spread = distance(across, below, half, shape.radii) / (SHADOW_SIGMA * shape.scale);
            let shade = shape.shadow_alpha / (1.0 + (1.7 * spread).exp()) * (1.0 - covered);
            let content = channels(*pixel);
            let alpha = (covered + shade) * 255.0;
            *pixel = content.into_iter().zip(border).zip(shadow).fold(
                alpha.round() as u32,
                |color, ((content, border), shadow)| {
                    let face = content * filled + border * (1.0 - filled);
                    color << 8 | (face * covered + shadow * shade).round() as u32
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_is_rounded_framed_and_shaded() {
        let mut shape = Shape {
            width: 60,
            height: 30,
            margin: 7,
            radii: [12.0, 12.0],
            frame: 1.0,
            border: 0x112233,
            shadow: 0,
            shadow_alpha: 0.5,
            scale: 1.0,
        };
        let draw = |shape: &Shape| {
            let mut pixels = vec![0xABCDEF; 74 * 44];
            compose(&mut pixels, shape);
            move |x: usize, y: usize| pixels[y * 74 + x]
        };
        let at = draw(&shape);
        assert_eq!(at(37, 22), 0xFFABCDEF);
        assert_eq!(at(37, 7), 0xFF112233);
        let alpha = |color: u32| color >> 24;
        // 角は影だけで、下の影は上より濃い
        assert!(alpha(at(7, 7)) < 128 && alpha(at(7, 36)) < 128);
        assert!(alpha(at(37, 38)) > alpha(at(37, 5)));
        assert!(alpha(at(0, 0)) < 8);

        shape.radii = [8.0, 0.0];
        let at = draw(&shape);
        assert!(alpha(at(7, 7)) < 128);
        assert_eq!(at(7, 36), 0xFF112233);
    }
}
