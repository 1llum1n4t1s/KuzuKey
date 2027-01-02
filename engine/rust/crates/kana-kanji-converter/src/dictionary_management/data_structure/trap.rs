use std::ops::Range;

#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外の添字で停止する。同じ入力で同じく panic にする"
)]
pub(super) fn at<T: Copy>(slice: &[T], index: usize) -> T {
    slice[index]
}

#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外の添字で停止する。同じ入力で同じく panic にする"
)]
pub(super) fn at_mut<T>(slice: &mut [T], index: usize) -> &mut T {
    &mut slice[index]
}

#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外のスライスで停止する。同じ入力で同じく panic にする"
)]
pub(super) fn sub<T>(slice: &[T], range: Range<usize>) -> &[T] {
    &slice[range]
}

#[expect(
    clippy::expect_used,
    reason = "Swift の UInt32(Int) は収まらないと停止する"
)]
pub(super) fn to_u32(value: usize) -> u32 {
    u32::try_from(value).expect("value does not fit in UInt32")
}

#[expect(
    clippy::expect_used,
    reason = "Swift の UInt16(Int) は収まらないと停止する"
)]
pub(super) fn to_u16(value: i64) -> u16 {
    u16::try_from(value).expect("value does not fit in UInt16")
}

#[expect(
    clippy::expect_used,
    reason = "Swift は負の添字・不正な範囲で停止する（または未定義の動作になる）"
)]
pub(super) fn to_index(value: i64) -> usize {
    usize::try_from(value).expect("negative index")
}

pub(super) fn make_range(start: i64, end: i64) -> Range<usize> {
    assert_range(start, end);
    to_index(start)..to_index(end)
}

#[expect(clippy::panic, reason = "Swift は start > end の Range で停止する")]
fn assert_range(start: i64, end: i64) {
    if start > end {
        panic!("Range requires lowerBound <= upperBound");
    }
}
