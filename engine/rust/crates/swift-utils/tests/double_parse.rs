//! Swift 6.4.3（Windows）の `Double(String)`、および `Float(String)`・`Double(String)` の `nan(payload)` の実測との照合。
//! `tests/golden/double_parse.json` は `[入力, bitPattern（nil は null）]`、
//! `tests/golden/nan_parse.json` は `[入力, Float の bitPattern, Double の bitPattern]`（nil は null）の列。
//! 生成は `tools/swift-golden` の `probe` モード。

use swift_utils::float_parse::{swift_double, swift_float};

#[test]
fn matches_swift_double_for_all_inputs() {
    let cases: Vec<(String, Option<u64>)> =
        serde_json::from_str(include_str!("golden/double_parse.json")).unwrap();
    assert!(cases.len() > 250);
    let bad: Vec<_> = cases
        .iter()
        .filter(|(s, want)| swift_double(s).map(f64::to_bits) != *want)
        .map(|(s, want)| {
            format!(
                "{s:?}: swift={want:?} rust={:?}",
                swift_double(s).map(f64::to_bits)
            )
        })
        .collect();
    assert!(
        bad.is_empty(),
        "{} 件が不一致:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[test]
fn matches_swift_nan_payloads() {
    let cases: Vec<(String, Option<u32>, Option<u64>)> =
        serde_json::from_str(include_str!("golden/nan_parse.json")).unwrap();
    assert!(cases.len() > 50);
    let bad: Vec<_> = cases
        .iter()
        .filter_map(|(s, f32_want, f64_want)| {
            let f32_got = swift_float(s).map(f32::to_bits);
            let f64_got = swift_double(s).map(f64::to_bits);
            (f32_got != *f32_want || f64_got != *f64_want).then(|| {
                format!("{s:?}: swift=({f32_want:?}, {f64_want:?}) rust=({f32_got:?}, {f64_got:?})")
            })
        })
        .collect();
    assert!(
        bad.is_empty(),
        "{} 件が不一致:\n{}",
        bad.len(),
        bad.join("\n")
    );
}
