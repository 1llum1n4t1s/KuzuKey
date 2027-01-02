use std::borrow::Cow;
use std::path::{Path, PathBuf};

use shared::AppearanceConfig;
use wry::http::{header, Request, Response, StatusCode};

pub const FONT_SCHEME: &str = "kuzukey";
pub const FONT_ORIGIN: &str = "http://kuzukey.localhost";
pub const BUNDLED_FAMILY: &str = "IBM Plex Sans JP";

const APP_ICON: &[u8] = include_bytes!("../../../frontend/src-tauri/icons/64x64.png");
const FONT_FILES: [&str; 2] = ["IBMPlexSansJP-Regular.woff2", "IBMPlexSansJP-Bold.woff2"];

pub const PAGE_HEAD: &str = concat!(
    r#"<!DOCTYPE html>
<html lang="ja">
<head>
<meta charset="utf-8">
<style>
"#,
    include_str!("palette.css"),
    include_str!("base.css"),
    "</style>\n<script>\n",
    include_str!("appearance.js"),
    "</script>\n",
);

fn fonts_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("fonts"))
}

pub fn load() -> Option<AppearanceConfig> {
    let Some(path) = shared::settings_path() else {
        return Some(AppearanceConfig::default());
    };
    match std::fs::read(path) {
        Ok(bytes) => Some(parse(&bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Some(AppearanceConfig::default())
        }
        Err(_) => None,
    }
}

pub fn parse(json: &[u8]) -> AppearanceConfig {
    shared::parse_settings_json(json)
        .and_then(|value| value.get("appearance").cloned())
        .and_then(|value| serde_json::from_value::<AppearanceConfig>(value).ok())
        .unwrap_or_default()
        .sanitized()
}

pub fn initialization_script(config: &AppearanceConfig) -> String {
    format!("window.__appearance = {};", json(config))
}

pub fn apply_script(config: &AppearanceConfig) -> String {
    format!("setAppearance({})", json(config))
}

fn json(config: &AppearanceConfig) -> String {
    serde_json::json!({ "family": config.font_family, "size": config.font_size, "theme": config.theme, "bold": config.bold, "gloss": config.show_gloss, "glass": config.liquid_glass }).to_string()
}

pub fn asset_protocol(
    _id: wry::WebViewId,
    request: Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    let name = request.uri().path().trim_start_matches('/');
    if name == "icon.png" {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/png")
            .body(Cow::Borrowed(APP_ICON))
            .unwrap_or_else(|_| Response::new(Cow::Borrowed(APP_ICON)));
    }
    let name = name.strip_prefix("fonts/").unwrap_or(name);
    let bytes = FONT_FILES
        .contains(&name)
        .then(|| fonts_dir().map(|dir| read_font(&dir, name)))
        .flatten()
        .flatten();

    match bytes {
        Some(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "font/woff2")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .header(header::CACHE_CONTROL, "max-age=3600")
            .body(Cow::Owned(bytes)),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(Cow::Borrowed(&[][..])),
    }
    .unwrap_or_else(|_| Response::new(Cow::Borrowed(&[][..])))
}

fn read_font(dir: &Path, name: &str) -> Option<Vec<u8>> {
    std::fs::read(dir.join(name)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_reads_settings_or_falls_back_to_defaults() {
        let default = AppearanceConfig::default();
        assert_eq!(parse(b"not json"), default);
        assert_eq!(parse(b"{}"), default);
        assert_eq!(parse(br#"{"appearance":{"font_size":"big"}}"#), default);
        assert_eq!(parse(b"\xEF\xBB\xBF{}"), default);
        assert_eq!(parse(br#"{"appearance":{"theme":"neon"}}"#), default);
        let config = parse(
            br#"{"appearance":{"font_family":"BIZ UDPGothic","font_size":22,"theme":"dark"}}"#,
        );
        assert_eq!(config.font_family, "BIZ UDPGothic");
        assert_eq!(config.font_size, 22.0);
        assert_eq!(config.theme, "dark");
    }

    #[test]
    fn protocol_only_serves_whitelisted_names() {
        let request = |path: &str| {
            Request::builder()
                .uri(format!("{FONT_ORIGIN}{path}"))
                .body(Vec::new())
                .unwrap()
        };
        let id = "test";
        for path in [
            "/fonts/../ui.exe",
            "/fonts/other.woff2",
            "/ui.exe",
            "/fonts/",
        ] {
            let response = asset_protocol(id, request(path));
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }
}
