//! `String.applyingTransform(.fullwidthToHalfwidth, reverse:)`
//!
//! 元は ICU の変換。Swift で実測した 1 文字ごとの対応表（`width_table.rs`）で同じ結果を返す
//! （2 文字の組で結果が変わる例は実測に無かった）。

use super::width_table;

/// `applyingTransform(.fullwidthToHalfwidth, reverse:)`
#[must_use]
pub fn fullwidth_to_halfwidth(string: &str, reverse: bool) -> String {
    let mut out = String::with_capacity(string.len());
    for c in string.chars() {
        let mapped = if reverse {
            width_table::reverse(c)
        } else {
            width_table::forward(c)
        };
        match mapped {
            Some(m) => out.push_str(m),
            None => out.push(c),
        }
    }
    out
}
