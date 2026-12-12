//! Swift が停止（trap）する所を Rust でも panic にするための小さな補助（`dictionary_management/trap.rs` と同じ考え方）。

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

/// `slice[range]`（範囲外は停止）。
#[expect(
    clippy::indexing_slicing,
    reason = "Swift も配列の範囲外のスライスで停止する。同じ入力で同じく panic にする"
)]
pub(super) fn sub<T>(slice: &[T], range: std::ops::Range<usize>) -> &[T] {
    // INFALLIBLE: 正しい状態では範囲内。範囲外なら Swift も停止する。
    &slice[range]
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
