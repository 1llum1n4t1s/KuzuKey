//! Swift が停止（trap）する所を Rust でも panic にするための小さな補助。
//!
//! 添字の範囲外・`UInt32(x)` などの値が収まらない変換は、Swift では実行を止める。
//! 同じ入力で同じように止まるよう、ここに局所的な `#[expect]` を集める。

use std::ops::Range;

/// `slice[index]`（範囲外は停止）。
#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外の添字で停止する。同じ入力で同じく panic にする"
)]
pub(super) fn at<T: Copy>(slice: &[T], index: usize) -> T {
    // INFALLIBLE: 正しい LOUDS では範囲内。壊れたデータでは Swift も範囲外で停止する。
    slice[index]
}

/// `&mut slice[index]`（範囲外は停止）。
#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外の添字で停止する。同じ入力で同じく panic にする"
)]
pub(super) fn at_mut<T>(slice: &mut [T], index: usize) -> &mut T {
    // INFALLIBLE: 正しい LOUDS では範囲内。壊れたデータでは Swift も範囲外で停止する。
    &mut slice[index]
}

/// `slice[range]`（範囲外は停止）。
#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外のスライスで停止する。同じ入力で同じく panic にする"
)]
pub(super) fn sub<T>(slice: &[T], range: Range<usize>) -> &[T] {
    // INFALLIBLE: 正しい LOUDS では範囲内。壊れたデータでは Swift も範囲外で停止する。
    &slice[range]
}

/// `UInt32(value)`（収まらなければ停止）。
#[expect(
    clippy::expect_used,
    reason = "Swift の UInt32(Int) は収まらないと停止する"
)]
pub(super) fn to_u32(value: usize) -> u32 {
    // INFALLIBLE: LOUDS 形式は 4GB 未満が前提。超えると Swift も停止する。
    u32::try_from(value).expect("value does not fit in UInt32")
}

/// `UInt16(value)`（収まらなければ停止）。
#[expect(
    clippy::expect_used,
    reason = "Swift の UInt16(Int) は収まらないと停止する"
)]
pub(super) fn to_u16(value: i64) -> u16 {
    // INFALLIBLE: loudstxt3 の ID・件数は 16 ビット。超えると Swift も停止する。
    u16::try_from(value).expect("value does not fit in UInt16")
}

/// 添字として使う `Int` を `usize` にする（負なら停止）。
#[expect(
    clippy::expect_used,
    reason = "Swift は負の添字・不正な範囲で停止する（または未定義の動作になる）"
)]
pub(super) fn to_index(value: i64) -> usize {
    // INFALLIBLE: 正しい LOUDS では非負。
    usize::try_from(value).expect("negative index")
}

/// `start ..< end`（`start > end` は停止。負は添字として使えないので停止）。
pub(super) fn make_range(start: i64, end: i64) -> Range<usize> {
    // INFALLIBLE: 正しい LOUDS では 0 <= start <= end。
    assert_range(start, end);
    to_index(start)..to_index(end)
}

#[expect(clippy::panic, reason = "Swift は start > end の Range で停止する")]
fn assert_range(start: i64, end: i64) {
    if start > end {
        // INFALLIBLE: 正しい LOUDS では start <= end。
        panic!("Range requires lowerBound <= upperBound");
    }
}
