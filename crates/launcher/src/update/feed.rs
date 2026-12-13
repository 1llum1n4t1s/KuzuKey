//! 配信元の `latest.json` と `.sha256` の解析（形は scripts/Publish-R2.ps1 と release.yml）。

use super::version::Version;
use serde::Deserialize;

pub const LATEST_PATH: &str = "latest.json";
pub const MAX_LATEST_BYTES: u64 = 16 * 1024;
pub const MAX_SHA256_BYTES: u64 = 1024;
pub const MAX_SETUP_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    pub version: Version,
    /// インストーラーの、配信元の先頭からのパス。
    pub setup: String,
    pub sha256: String,
}

pub fn setup_file_name(version: Version) -> String {
    format!("kuzukey-setup-{version}.exe")
}

/// 取得先を配信元が自由に指定できないように、`setup` と `sha256` は版から決まる形だけを受け付ける。
pub fn parse_latest(bytes: &[u8]) -> Option<Feed> {
    #[derive(Deserialize)]
    struct Latest {
        version: String,
        setup: String,
        sha256: String,
    }

    if bytes.len() as u64 > MAX_LATEST_BYTES {
        return None;
    }
    let latest: Latest = serde_json::from_slice(bytes).ok()?;
    let version = Version::parse(&latest.version)?;
    let setup = format!("{version}/{}", setup_file_name(version));
    if latest.setup != setup || latest.sha256 != format!("{setup}.sha256") {
        return None;
    }
    Some(Feed {
        version,
        setup,
        sha256: latest.sha256,
    })
}

/// `<64 桁の小文字の 16 進数>  kuzukey-setup-<版>.exe`（末尾の改行は許す）。
pub fn parse_sha256(bytes: &[u8], version: Version) -> Option<String> {
    if bytes.len() as u64 > MAX_SHA256_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let text = text.strip_suffix('\n').unwrap_or(text);
    let text = text.strip_suffix('\r').unwrap_or(text);
    let (hash, name) = text.split_once("  ")?;
    (is_sha256(hash) && name == setup_file_name(version)).then(|| hash.to_string())
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn latest(version: &str, setup: &str, sha256: &str) -> Option<Feed> {
        let json = format!(r#"{{"version":"{version}","setup":"{setup}","sha256":"{sha256}"}}"#);
        parse_latest(json.as_bytes())
    }

    #[test]
    fn accepts_the_published_feed() {
        let setup = "0.1.1/kuzukey-setup-0.1.1.exe";
        let feed = latest("0.1.1", setup, &format!("{setup}.sha256")).unwrap();
        assert_eq!(feed.version, Version(0, 1, 1));
        assert_eq!(feed.setup, setup);
        assert_eq!(feed.sha256, format!("{setup}.sha256"));
    }

    #[test]
    fn rejects_other_paths_versions_and_oversize() {
        let setup = "0.1.1/kuzukey-setup-0.1.1.exe";
        let sha = "0.1.1/kuzukey-setup-0.1.1.exe.sha256";
        assert!(latest("0.1", setup, sha).is_none());
        assert!(latest("0.1.2", setup, sha).is_none());
        assert!(latest("0.1.1", "https://example.com/x.exe", sha).is_none());
        assert!(latest("0.1.1", "0.1.1/../kuzukey-setup-0.1.1.exe", sha).is_none());
        assert!(latest("0.1.1", setup, "0.1.1/other.sha256").is_none());
        assert!(parse_latest(br#"{"version":"0.1.1"}"#).is_none());
        assert!(parse_latest(b"<html>").is_none());
        let padded = format!(
            r#"{{"version":"0.1.1","setup":"{setup}","sha256":"{sha}","x":"{}"}}"#,
            "a".repeat(MAX_LATEST_BYTES as usize)
        );
        assert!(parse_latest(padded.as_bytes()).is_none());
    }

    #[test]
    fn reads_the_hash_line_only_for_the_expected_file() {
        let version = Version(0, 1, 1);
        let hash = "0123456789abcdef".repeat(4);
        let line = format!("{hash}  kuzukey-setup-0.1.1.exe");
        for ok in [line.clone(), format!("{line}\n"), format!("{line}\r\n")] {
            assert_eq!(parse_sha256(ok.as_bytes(), version), Some(hash.clone()));
        }
        for bad in [
            format!("{hash} kuzukey-setup-0.1.1.exe"),
            format!("{hash}  kuzukey-setup-0.1.2.exe"),
            format!("{}  kuzukey-setup-0.1.1.exe", hash.to_uppercase()),
            format!("{}  kuzukey-setup-0.1.1.exe", &hash[1..]),
            format!("{line}\n{line}"),
            hash.clone(),
        ] {
            assert_eq!(parse_sha256(bad.as_bytes(), version), None, "{bad:?}");
        }
        let long = "a".repeat(MAX_SHA256_BYTES as usize + 1);
        assert_eq!(parse_sha256(long.as_bytes(), version), None);
    }
}
