//! Swift 6.4.3（Windows）の `Float(String)` で実測した結果との照合。
//! `tests/golden/float_parse.json` は `[入力, 戻り値の bitPattern（nil は null）]` の列。
//! 生成手順は MAP.md の「照合用ツール」を参照。
#![expect(
    clippy::unwrap_used,
    reason = "テストの補助関数。同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use swift_utils::float_parse::swift_float;

fn golden() -> Vec<(String, Option<u32>)> {
    serde_json::from_str(include_str!("golden/float_parse.json")).unwrap()
}

#[test]
fn matches_swift_float_for_all_inputs() {
    let cases = golden();
    assert!(cases.len() > 200);
    let bad: Vec<_> = cases
        .iter()
        .filter(|(s, want)| swift_float(s).map(f32::to_bits) != *want)
        .map(|(s, want)| {
            format!(
                "{s:?}: swift={want:?} rust={:?}",
                swift_float(s).map(f32::to_bits)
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
fn std_parse_differs_on_swift_only_forms() {
    // 標準の `f32::from_str` との差（置き換えた理由）。差が 0 になったらこの関数は不要。
    let diff = golden()
        .iter()
        .filter(|(s, want)| s.parse::<f32>().ok().map(f32::to_bits) != *want)
        .count();
    println!("std parse diff: {diff}");
    assert!(diff > 0);
}
