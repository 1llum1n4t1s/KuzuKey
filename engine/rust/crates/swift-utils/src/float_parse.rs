#[derive(Clone, Copy)]
struct Format {
    mant_bits: u32,
    exp_bits: u32,
    payload_mask: u64,
}

const F32: Format = Format {
    mant_bits: 23,
    exp_bits: 8,
    payload_mask: 0x1f_ffff,
};
const F64: Format = Format {
    mant_bits: 52,
    exp_bits: 11,
    payload_mask: 0x3_ffff_ffff_ffff,
};

impl Format {
    const fn sign_bit(self) -> u64 {
        1 << (self.mant_bits + self.exp_bits)
    }
    const fn inf(self) -> u64 {
        ((1 << self.exp_bits) - 1) << self.mant_bits
    }
    const fn quiet(self) -> u64 {
        1 << (self.mant_bits - 1)
    }
    const fn bias(self) -> i64 {
        (1 << (self.exp_bits - 1)) - 1
    }
}

#[must_use]
pub fn swift_float(s: &str) -> Option<f32> {
    parse_bits(s, F32).map(|bits| f32::from_bits(u32::try_from(bits).unwrap_or(0)))
}

#[must_use]
pub fn swift_double(s: &str) -> Option<f64> {
    parse_bits(s, F64).map(f64::from_bits)
}

fn parse_bits(s: &str, fmt: Format) -> Option<u64> {
    let (negative, body) = match s.as_bytes().first() {
        Some(b'-') => (true, s.get(1..)?),
        Some(b'+') => (false, s.get(1..)?),
        _ => (false, s),
    };
    let sign_bit = if negative { fmt.sign_bit() } else { 0 };
    if let Some(bits) = parse_special(body, fmt) {
        return Some(bits | sign_bit);
    }
    if let Some(hex) = body.strip_prefix("0x") {
        return parse_hex(hex, fmt).map(|bits| bits | sign_bit);
    }
    if is_decimal(body.as_bytes()) {
        return if fmt.mant_bits == F32.mant_bits {
            s.parse::<f32>().ok().map(|v| u64::from(v.to_bits()))
        } else {
            s.parse::<f64>().ok().map(f64::to_bits)
        };
    }
    None
}

fn parse_special(body: &str, fmt: Format) -> Option<u64> {
    if body.eq_ignore_ascii_case("inf") || body.eq_ignore_ascii_case("infinity") {
        return Some(fmt.inf());
    }
    let head = |name: &str| {
        let (h, r) = (body.get(..name.len())?, body.get(name.len()..)?);
        h.eq_ignore_ascii_case(name).then_some(r)
    };
    let (base, rest) = if let Some(r) = head("snan") {
        (fmt.inf() | (fmt.quiet() >> 1), r)
    } else {
        (fmt.inf() | fmt.quiet(), head("nan")?)
    };
    if rest.is_empty() {
        return Some(base);
    }
    let payload = rest.strip_prefix('(')?.strip_suffix(')')?;
    let value = parse_nan_payload(payload)?;
    Some(base | (value & fmt.payload_mask))
}

fn parse_nan_payload(p: &str) -> Option<u64> {
    let (radix, digits) = if let Some(h) = p.strip_prefix("0x") {
        (16, h)
    } else if p.starts_with('0') {
        (8, p)
    } else {
        (10, p)
    };
    let mut value = 0_u64;
    for c in digits.chars() {
        let d = c.to_digit(radix)?;
        value = value
            .wrapping_mul(u64::from(radix))
            .wrapping_add(u64::from(d));
    }
    Some(value)
}

fn is_decimal(b: &[u8]) -> bool {
    let digits = |from: usize| {
        b.iter()
            .skip(from)
            .take_while(|c| c.is_ascii_digit())
            .count()
    };
    let int = digits(0);
    let mut i = int;
    let mut frac = 0;
    if b.get(i) == Some(&b'.') {
        i += 1;
        frac = digits(i);
        i += frac;
    }
    if int == 0 && frac == 0 {
        return false;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let exp = digits(i);
        if exp == 0 {
            return false;
        }
        i += exp;
    }
    i == b.len()
}

fn parse_hex(s: &str, fmt: Format) -> Option<u64> {
    let mut mant = 0_u64;
    let mut sticky = false;
    let mut exp = 0_i64;
    let mut seen_digit = false;
    let mut seen_point = false;
    let mut chars = s.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c == '.' {
            if seen_point {
                return None;
            }
            seen_point = true;
        } else if let Some(d) = c.to_digit(16) {
            seen_digit = true;
            if mant >> 60 == 0 {
                mant = (mant << 4) | u64::from(d);
                if seen_point {
                    exp -= 4;
                }
            } else {
                sticky |= d != 0;
                if !seen_point {
                    exp += 4;
                }
            }
        } else {
            break;
        }
        chars.next();
    }
    if !seen_digit {
        return None;
    }
    match chars.next() {
        None => {}
        Some('p' | 'P') => {
            let mut negative = false;
            if let Some(&c) = chars.peek()
                && (c == '+' || c == '-')
            {
                negative = c == '-';
                chars.next();
            }
            let mut value = 0_i64;
            let mut any = false;
            for c in chars.by_ref() {
                let d = c.to_digit(10)?;
                any = true;
                value = (value * 10 + i64::from(d)).min(1_000_000);
            }
            if !any {
                return None;
            }
            exp += if negative { -value } else { value };
        }
        Some(_) => return None,
    }
    Some(round_to_bits(mant, sticky, exp, fmt))
}

fn round_to_bits(mant: u64, sticky: bool, exp: i64, fmt: Format) -> u64 {
    if mant == 0 {
        return 0;
    }
    let mant_bits = i64::from(fmt.mant_bits);
    let min_exp = 1 - fmt.bias();
    let lz = i64::from(mant.leading_zeros());
    let normalized = u128::from(mant << lz);
    let top = exp - lz + 63;
    if top > fmt.bias() {
        return fmt.inf();
    }
    let precision = (top - (min_exp - mant_bits) + 1).min(mant_bits + 1);
    let drop = 64 - precision;
    if drop > 100 {
        return 0;
    }
    let drop = u32::try_from(drop).unwrap_or(100);
    let kept = normalized >> drop;
    let rem = normalized & ((1_u128 << drop) - 1);
    let half = 1_u128 << (drop - 1);
    let up = rem > half || (rem == half && (sticky || kept & 1 == 1));
    let kept = u64::try_from(kept + u128::from(up)).unwrap_or(u64::MAX);
    if top >= min_exp {
        let biased = u64::try_from(top + fmt.bias()).unwrap_or(0);
        (biased << fmt.mant_bits) + (kept - (1 << fmt.mant_bits))
    } else {
        kept
    }
}
