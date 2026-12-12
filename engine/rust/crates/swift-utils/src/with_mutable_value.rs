//! `WithMutableValue.swift`

/// 値を `inout` で渡して加工する。
pub fn with_mutable_value<T>(value: &mut T, process: impl FnOnce(&mut T)) {
    process(value);
}
