//! `NumberFormatter`（`numberStyle = .spellOut`、`locale = ja-JP`）が整数に返す漢数字。
//!
//! 元は Foundation（ICU の日本語の規則）に任せている。呼び出し元（`getWiseDicdata`）は絶対値が 1E12 以下の整数に絞るので、
//! その範囲は `swift-golden` の `dicdata` モードで実測した結果（`tests/golden/dicdata.json` の `spellOut`、-1000 から 12000 の全部と
//! 位の境目・乱数、絶対値 9E12 まで）と全件照合している（`tests/dictionary_management_golden.rs`）。

/// 0 から 9 の漢数字
const DIGITS: [&str; 10] = ["〇", "一", "二", "三", "四", "五", "六", "七", "八", "九"];

/// 4 桁ごとの位（万・億・兆）
const GROUP_UNITS: [&str; 4] = ["", "万", "億", "兆"];

/// 1 から 9999 を、千・百・十の位だけを使った漢数字にする。千・百・十の前の「一」は付けない。
fn spell_group(value: u32) -> String {
    let mut out = String::new();
    let places: [(u32, &str); 3] = [(1000, "千"), (100, "百"), (10, "十")];
    let mut rest = value;
    for (unit, name) in places {
        let digit = rest / unit;
        rest %= unit;
        match digit {
            0 => {}
            1 => out.push_str(name),
            d => {
                out.push_str(digit_name(d));
                out.push_str(name);
            }
        }
    }
    if rest > 0 {
        out.push_str(digit_name(rest));
    }
    out
}

fn digit_name(digit: u32) -> &'static str {
    DIGITS
        .get(usize::try_from(digit).unwrap_or(0))
        .copied()
        .unwrap_or("")
}

/// `NumberFormatter.string(from: NSNumber(value: n))`（`.spellOut`・`ja-JP`）。
///
/// 実測したのは絶対値 9E12 までで、規則は兆までの 4 つの位で決まる。絶対値が 1E16 以上は `None`（実測していない。
/// 呼び出し側が 1E12 に絞るので使われない）。
#[must_use]
pub fn spell_out(n: i64) -> Option<String> {
    let magnitude = n.unsigned_abs();
    if magnitude >= 10_000_000_000_000_000 {
        return None;
    }
    let mut out = String::new();
    if n < 0 {
        out.push_str("マイナス");
    }
    if magnitude == 0 {
        out.push_str(DIGITS.first().copied().unwrap_or(""));
        return Some(out);
    }
    // 4 桁ごとに分け、上の位から並べる
    let mut groups: Vec<u32> = Vec::new();
    let mut rest = magnitude;
    while rest > 0 {
        groups.push(u32::try_from(rest % 10_000).unwrap_or(0));
        rest /= 10_000;
    }
    for (index, &group) in groups.iter().enumerate().rev() {
        if group == 0 {
            continue;
        }
        if group == 1 && index > 0 {
            out.push_str(DIGITS.get(1).copied().unwrap_or(""));
        } else {
            out.push_str(&spell_group(group));
        }
        out.push_str(GROUP_UNITS.get(index).copied().unwrap_or(""));
    }
    Some(out)
}
