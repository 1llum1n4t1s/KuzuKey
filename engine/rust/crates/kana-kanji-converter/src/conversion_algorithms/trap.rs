#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外の添字で停止する。同じ入力で同じく panic にする"
)]
pub(super) fn at_ref<T>(slice: &[T], index: usize) -> &T {
    &slice[index]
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
pub(super) fn sub<T>(slice: &[T], range: std::ops::Range<usize>) -> &[T] {
    &slice[range]
}

#[expect(
    clippy::expect_used,
    reason = "Swift の強制アンラップ `!` は nil で停止する"
)]
pub(super) fn unwrap_or_trap<T>(value: Option<T>) -> T {
    value.expect("Unexpectedly found nil while unwrapping an Optional value")
}

#[expect(clippy::expect_used, reason = "Swift の配列は負の添字で停止する")]
pub(super) fn to_index(value: i64) -> usize {
    usize::try_from(value).expect("Negative array index")
}
