//! `x.y.z` の版。

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u64, pub u64, pub u64);

impl Version {
    /// `(0|[1-9]\d*)` の 3 要素だけを受け付ける。
    pub fn parse(text: &str) -> Option<Version> {
        let mut parts = text.split('.').map(component);
        let version = Version(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }

    /// `0.1.0-alpha.1` のような版の、数値の部分。
    pub fn numeric_prefix(text: &str) -> Option<Version> {
        Version::parse(text.split('-').next()?)
    }
}

fn component(part: &str) -> Option<u64> {
    let digits = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let leading_zero = part.len() > 1 && part.starts_with('0');
    if !digits || leading_zero {
        return None;
    }
    part.parse().ok()
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exactly_three_plain_numbers() {
        assert_eq!(Version::parse("0.1.0"), Some(Version(0, 1, 0)));
        assert_eq!(Version::parse("10.20.300"), Some(Version(10, 20, 300)));
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.02.3",
            "1.2.03",
            "1.2.+3",
            "-1.2.3",
            "1.2.3-alpha",
            " 1.2.3",
            "1.2.3\n",
            "1..3",
            "1.2.99999999999999999999",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn compares_numerically_and_reads_the_numeric_prefix() {
        assert!(Version(0, 10, 0) > Version(0, 9, 9));
        assert!(Version(1, 0, 0) > Version(0, 99, 99));
        assert!(Version(0, 1, 10) > Version(0, 1, 9));
        assert_eq!(
            Version::numeric_prefix("0.1.0-alpha.1"),
            Some(Version(0, 1, 0))
        );
        assert_eq!(Version::numeric_prefix("0.2.0"), Some(Version(0, 2, 0)));
        assert_eq!(Version::numeric_prefix("alpha"), None);
        assert_eq!(Version(0, 1, 2).to_string(), "0.1.2");
    }
}
