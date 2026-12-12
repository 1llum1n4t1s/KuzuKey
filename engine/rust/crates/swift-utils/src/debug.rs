//! `Debug.swift`: `debug(...)`。
//!
//! Swift は `#if DEBUG` のときだけ標準出力へ書く。ここでは cargo の feature `debug` が
//! 有効なときだけ書く。無効なときは引数を評価もしない（Swift の `@autoclosure` と同じ）。

/// 引数を空白で区切って標準出力へ 1 行書く（feature `debug` のときだけ）。
#[macro_export]
macro_rules! debug {
    ($($item:expr),+ $(,)?) => {{
        // feature の判定は swift-utils 側の関数で行う（呼び出し側の crate の feature には左右されない）。
        if $crate::debug::is_enabled() {
            let items: ::std::vec::Vec<::std::string::String> =
                ::std::vec![$(::std::format!("{}", $item)),+];
            $crate::stdout::print_line(&items.join(" "));
        }
    }};
}

/// feature `debug`（swift-utils の feature）が有効か。
#[must_use]
pub const fn is_enabled() -> bool {
    cfg!(feature = "debug")
}

#[cfg(test)]
mod tests {
    #[test]
    fn debug_macro_compiles_with_any_arity() {
        crate::debug!("a");
        crate::debug!("a", 1, 2.5);
        crate::debug!("a", "b", "c", "d", "e", "f", "g", "h", "i", "j");
    }

    #[test]
    fn arguments_are_not_evaluated_when_disabled() {
        let called = std::cell::Cell::new(false);
        crate::debug!({
            called.set(true);
            "x"
        });
        assert_eq!(called.get(), super::is_enabled());
    }
}
