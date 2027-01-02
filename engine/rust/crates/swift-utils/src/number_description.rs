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

fn split_scientific(text: &str) -> (String, i32) {
    let (mantissa, exp) = text.split_once('e').unwrap_or((text, "0"));
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    (digits, exp.parse().unwrap_or(0))
}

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
    let exponential = exponent10 < -4 || magnitude > 16_777_216_f32;
    describe(negative, &digits, exponent10, exponential)
}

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
    let exponential = exponent10 < -4 || magnitude > 9_007_199_254_740_992_f64;
    describe(negative, &digits, exponent10, exponential)
}
