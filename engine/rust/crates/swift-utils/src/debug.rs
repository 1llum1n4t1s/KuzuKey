#[macro_export]
macro_rules! debug {
    ($($item:expr),+ $(,)?) => {{
        if $crate::debug::is_enabled() {
            let items: ::std::vec::Vec<::std::string::String> =
                ::std::vec![$(::std::format!("{}", $item)),+];
            $crate::stdout::print_line(&items.join(" "));
        }
    }};
}

#[must_use]
pub const fn is_enabled() -> bool {
    cfg!(feature = "debug")
}

#[cfg(test)]
mod tests {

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
