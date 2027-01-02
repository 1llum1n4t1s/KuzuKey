use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);

fn next_u64() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let nanos = u64::try_from(nanos & u128::from(u64::MAX)).unwrap_or(0);
    let step = COUNTER.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
    let mut z = nanos ^ step;
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[expect(
    clippy::panic,
    reason = "Swift の `lower...upper` は lower > upper で停止する"
)]
pub(crate) fn random_int_in(lower: i64, upper: i64) -> i64 {
    if lower > upper {
        panic!("Range requires lowerBound <= upperBound");
    }
    let span = u128::try_from(i128::from(upper) - i128::from(lower) + 1).unwrap_or(1);
    let drawn = u128::from(next_u64()) % span;
    let value = i128::from(lower) + i128::try_from(drawn).unwrap_or(0);
    i64::try_from(value).unwrap_or(lower)
}

#[expect(
    clippy::panic,
    reason = "Swift の `lower...upper` と `Double.random` は不正な範囲で停止する"
)]
pub(crate) fn random_double_in(lower: f64, upper: f64) -> f64 {
    if lower.is_nan() || upper.is_nan() || lower > upper {
        panic!("Range requires lowerBound <= upperBound");
    }
    if !lower.is_finite() || !upper.is_finite() || !(upper - lower).is_finite() {
        panic!("There is no uniform distribution on an infinite range");
    }
    let unit = (next_u64() >> 11) as f64 / ((1_u64 << 53) as f64 - 1.0);
    lower + (upper - lower) * unit
}

pub(crate) fn random_index(count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    usize::try_from(next_u64() % u64::try_from(count).unwrap_or(1)).ok()
}

pub(crate) fn unique_identifier() -> String {
    format!("{:016X}-{:016X}", next_u64(), next_u64())
}
