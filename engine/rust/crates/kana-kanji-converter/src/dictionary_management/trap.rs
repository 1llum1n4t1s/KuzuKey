//! Swift が停止（trap）する所を Rust でも panic にするための小さな補助（`data_structure/trap.rs` と同じ考え方）。

/// `slice[index]`（範囲外は停止）。
#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外の添字で停止する。同じ入力で同じく panic にする"
)]
pub(super) fn at<T: Copy>(slice: &[T], index: usize) -> T {
    // INFALLIBLE: 正しい状態では範囲内。範囲外なら Swift も停止する。
    slice[index]
}

/// `&slice[index]`（範囲外は停止）。
#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外の添字で停止する。同じ入力で同じく panic にする"
)]
pub(super) fn at_ref<T>(slice: &[T], index: usize) -> &T {
    // INFALLIBLE: 正しい状態では範囲内。範囲外なら Swift も停止する。
    &slice[index]
}

/// `&mut slice[index]`（範囲外は停止）。
#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外の添字で停止する。同じ入力で同じく panic にする"
)]
pub(super) fn at_mut<T>(slice: &mut [T], index: usize) -> &mut T {
    // INFALLIBLE: 正しい状態では範囲内。範囲外なら Swift も停止する。
    &mut slice[index]
}

/// `UInt8(value)`（収まらなければ停止）。
#[expect(
    clippy::expect_used,
    reason = "Swift の UInt8(Int) は収まらないと停止する"
)]
pub(super) fn to_u8(value: usize) -> u8 {
    // INFALLIBLE: 収まらないとき Swift も停止する。
    u8::try_from(value).expect("value does not fit in UInt8")
}

/// `UInt32(value)`（収まらなければ停止）。
#[expect(
    clippy::expect_used,
    reason = "Swift の UInt32(Int) は収まらないと停止する"
)]
pub(super) fn to_u32(value: usize) -> u32 {
    // INFALLIBLE: 収まらないとき Swift も停止する。
    u32::try_from(value).expect("value does not fit in UInt32")
}

/// `LearningManager.today`: `UInt16(Int(Date().timeIntervalSince1970) / 86400) - 19000`
/// （`Int(Double)`・`UInt16(Int)`・`UInt16 - 19000` のどれかが収まらなければ停止する）。
#[expect(
    clippy::expect_used,
    reason = "Swift の Int(Double)・UInt16(Int)・UInt16 の引き算は収まらないと停止する"
)]
pub(super) fn today_from_seconds(seconds: f64) -> u16 {
    // INFALLIBLE: 現在時刻（2022 年 1 月 8 日から約 200 年）なら収まる。範囲外なら Swift も停止する。
    assert!(
        seconds.is_finite(),
        "Double value cannot be converted to Int"
    );
    let truncated = seconds.trunc();
    assert!(
        (-9.2e18..9.2e18).contains(&truncated),
        "Double value cannot be converted to Int"
    );
    let days = (truncated as i64) / 86_400;
    let days = u16::try_from(days).expect("Not enough bits to represent the passed value");
    days.checked_sub(19_000)
        .expect("Arithmetic operation results in an overflow")
}

/// `slice[range]`（範囲外は停止）。
#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外のスライスで停止する。同じ入力で同じく panic にする"
)]
pub(super) fn sub<T>(slice: &[T], range: std::ops::Range<usize>) -> &[T] {
    // INFALLIBLE: 正しい状態では範囲内。範囲外なら Swift も停止する。
    &slice[range]
}

/// `slice[range]`（`..<` でなく `...` や `[n...]` の形。範囲外は停止）。
#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外のスライスで停止する。同じ入力で同じく panic にする"
)]
pub(super) fn sub_from<T>(slice: &[T], start: usize) -> &[T] {
    // INFALLIBLE: 正しい状態では範囲内。範囲外なら Swift も停止する。
    &slice[start..]
}

/// 値が無いとき停止する（Swift の `!`）。
#[expect(
    clippy::expect_used,
    reason = "Swift の強制アンラップ `!` は nil で停止する"
)]
pub(super) fn unwrap_or_trap<T>(value: Option<T>) -> T {
    // INFALLIBLE: 呼び出し元の条件から nil にならない。nil なら Swift も停止する。
    value.expect("Unexpectedly found nil while unwrapping an Optional value")
}

/// `Int` を配列の添字にする（負なら停止）。
#[expect(clippy::expect_used, reason = "Swift の配列は負の添字で停止する")]
pub(super) fn to_index(value: i64) -> usize {
    // INFALLIBLE: 負のとき Swift も停止する。
    usize::try_from(value).expect("Negative array index")
}
