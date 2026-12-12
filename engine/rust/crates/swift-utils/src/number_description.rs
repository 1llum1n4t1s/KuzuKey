//! Swift の `Float` / `Double` の `description`（`"\(x)"`）の再現。
//!
//! 最短で読み戻せる桁を使い、整数でも `.0` を付ける。Swift で実測した規則:
//! - `nan` は符号・ペイロードによらず `nan`、無限大は `inf` / `-inf`
//! - 絶対値が `1e-4` 未満、または `Float` は `2^24` 超・`Double` は `2^53` 超のとき指数表記
//!   （`1e-05`、`1.6777218e+07`、`1e+16`。指数は符号つき 2 桁以上）

fn describe(negative: bool, digits: &str, exponent10: i32, exponential: bool) -> String {
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    let ndigits = i32::try_from(digits.len()).unwrap_or(i32::MAX);
    if exponential {
        let mut chars = digits.chars();
        if let Some(first) = chars.next() {
            out.push(first);
        }
        let rest: String = chars.collect();
        if !rest.is_empty() {
            out.push('.');
            out.push_str(&rest);
        }
        out.push('e');
        out.push(if exponent10 < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", exponent10.unsigned_abs()));
    } else if exponent10 >= 0 {
        let int_len = exponent10 + 1;
        if ndigits <= int_len {
            out.push_str(digits);
            for _ in 0..(int_len - ndigits) {
                out.push('0');
            }
            out.push_str(".0");
        } else {
            let split = usize::try_from(int_len).unwrap_or(0);
            out.push_str(digits.get(..split).unwrap_or(digits));
            out.push('.');
            out.push_str(digits.get(split..).unwrap_or(""));
        }
    } else {
        out.push_str("0.");
        for _ in 0..(-exponent10 - 1) {
            out.push('0');
        }
        out.push_str(digits);
    }
    out
}

/// `{:e}` の出力（例: `1.2345e-5`）を、符号なしの桁と 10 進指数に分ける。
fn split_scientific(text: &str) -> (String, i32) {
    let (mantissa, exp) = text.split_once('e').unwrap_or((text, "0"));
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    (digits, exp.parse().unwrap_or(0))
}

/// 最短の桁数 `n` を決めたあと、同じ桁数で厳密に丸め直す（ちょうど中間の値は偶数へ）。
/// Swift は最短の候補のうち元の値にもっとも近いものを選ぶ（`1989031.25` は `1989031.2`）。
/// Rust の最短表現は中間の値を切り上げることがあるので、桁数だけを借りる。
fn shortest_digits(shortest: &str, exact: impl Fn(usize) -> String) -> (String, i32) {
    let (digits, exponent10) = split_scientific(shortest);
    let precision = digits.len().saturating_sub(1);
    let (rounded, rounded_exp) = split_scientific(&exact(precision));
    if rounded.len() == digits.len() {
        (rounded, rounded_exp)
    } else {
        (digits, exponent10)
    }
}

/// `Float.description`
#[must_use]
pub fn float_description(value: f32) -> String {
    if value.is_nan() {
        return "nan".to_owned();
    }
    let negative = value.is_sign_negative();
    if value.is_infinite() {
        return if negative { "-inf" } else { "inf" }.to_owned();
    }
    if value == 0.0 {
        return if negative { "-0.0" } else { "0.0" }.to_owned();
    }
    let magnitude = value.abs();
    let (digits, exponent10) =
        shortest_digits(&format!("{magnitude:e}"), |p| format!("{magnitude:.p$e}"));
    // 2^24
    let exponential = exponent10 < -4 || magnitude > 16_777_216_f32;
    describe(negative, &digits, exponent10, exponential)
}

/// `Double.description`
#[must_use]
pub fn double_description(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_owned();
    }
    let negative = value.is_sign_negative();
    if value.is_infinite() {
        return if negative { "-inf" } else { "inf" }.to_owned();
    }
    if value == 0.0 {
        return if negative { "-0.0" } else { "0.0" }.to_owned();
    }
    let magnitude = value.abs();
    let (digits, exponent10) =
        shortest_digits(&format!("{magnitude:e}"), |p| format!("{magnitude:.p$e}"));
    // 2^53
    let exponential = exponent10 < -4 || magnitude > 9_007_199_254_740_992_f64;
    describe(negative, &digits, exponent10, exponential)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spot_values_match_swift() {
        assert_eq!(float_description(1.0), "1.0");
        assert_eq!(float_description(-4.7947006), "-4.7947006");
        assert_eq!(float_description(16_777_216.0), "16777216.0");
        assert_eq!(float_description(16_777_218.0), "1.6777218e+07");
        assert_eq!(float_description(1e-5), "1e-05");
        assert_eq!(float_description(0.0001), "0.0001");
        assert_eq!(float_description(f32::NAN), "nan");
        assert_eq!(float_description(-0.0), "-0.0");
        assert_eq!(double_description(1e16), "1e+16");
        assert_eq!(
            double_description(9_007_199_254_740_992.0),
            "9007199254740992.0"
        );
        assert_eq!(double_description(f64::NEG_INFINITY), "-inf");
        assert_eq!(double_description(5e-324), "5e-324");
    }
}
