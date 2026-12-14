//! 候補ウィンドウと入力モード表示のフォント・文字の大きさ。
//!
//! 設定（`%APPDATA%\KuzuKey\settings.json` の `appearance`）は、ウィンドウを出すたびに読み直す。
//! 設定アプリが保存した直後の変更が、ui の再起動なしで反映されるようにするため。
//! 同梱の IBM Plex Sans JP は exe の隣の `fonts` フォルダーにあり、独自スキームの `kuzukey://` で WebView に渡す。
//! フォルダーが無いとき（開発ビルド）は、システムのフォントで表示する。

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use shared::AppearanceConfig;
use wry::http::{header, Request, Response, StatusCode};

/// WebView から同梱フォントを読むための、独自スキームの名前。
pub const FONT_SCHEME: &str = "kuzukey";
/// Windows では、独自スキームは `http://<scheme>.localhost/` として WebView2 に見える。
pub const FONT_ORIGIN: &str = "http://kuzukey.localhost";
/// 同梱フォントの CSS 上のファミリー名。
pub const BUNDLED_FAMILY: &str = "IBM Plex Sans JP";

/// 候補ウィンドウの下端に出すアプリのアイコン。
const APP_ICON: &[u8] = include_bytes!("../../../frontend/src-tauri/icons/64x64.png");
/// 配信してよい同梱フォントのファイル名（アイコンとこれら以外は 404 にする）。
const FONT_FILES: [&str; 2] = ["IBMPlexSansJP-Regular.woff2", "IBMPlexSansJP-Bold.woff2"];

/// 候補ウィンドウと入力モード表示に共通の頭。各ページは、続けて固有の `<style>`・`<script>` を書き、`</head>` を閉じる。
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

/// 設定ファイルの `appearance` を読む。ファイルが無い・壊れている・項目が欠けているときは既定値で補う（書き戻さない）。
pub fn load() -> AppearanceConfig {
    shared::settings_path()
        .and_then(|path| std::fs::read(path).ok())
        .map(|bytes| parse(&bytes))
        .unwrap_or_default()
}

pub fn parse(json: &[u8]) -> AppearanceConfig {
    let json = json.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(json);
    serde_json::from_slice::<serde_json::Value>(json)
        .ok()
        .and_then(|value| value.get("appearance").cloned())
        .and_then(|value| serde_json::from_value::<AppearanceConfig>(value).ok())
        .unwrap_or_default()
        .sanitized()
}

/// ページの作成時に入れる初期値（DOMContentLoaded で `setAppearance` が使う）。
pub fn initialization_script(config: &AppearanceConfig) -> String {
    format!("window.__appearance = {};", json(config))
}

/// 表示中のページに設定を反映する。
pub fn apply_script(config: &AppearanceConfig) -> String {
    format!("setAppearance({})", json(config))
}

fn json(config: &AppearanceConfig) -> String {
    serde_json::json!({ "family": config.font_family, "size": config.font_size, "theme": config.theme }).to_string()
}

/// 同梱物の配信。`kuzukey://` 経由で、アプリのアイコンと、`fonts` フォルダーの許可したファイルだけを返す。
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
            // 呼び出し元のページは about:blank 扱いなので、別オリジンのフォント読み込みを許す。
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
    fn parse_falls_back_to_defaults() {
        let default = AppearanceConfig::default();
        assert_eq!(parse(b"not json"), default);
        assert_eq!(parse(b"{}"), default);
        assert_eq!(parse(br#"{"appearance":{"font_size":"big"}}"#), default);
        assert_eq!(parse(b"\xEF\xBB\xBF{}"), default);
    }

    #[test]
    fn parse_reads_and_sanitizes() {
        let config =
            parse(r#"{"appearance":{"font_family":"BIZ UDPGothic","font_size":22}}"#.as_bytes());
        assert_eq!(config.font_family, "BIZ UDPGothic");
        assert_eq!(config.font_size, 22.0);
        let config = parse(r#"{"appearance":{"font_family":"a\"b","font_size":500}}"#.as_bytes());
        assert_eq!(config.font_family, "");
        assert_eq!(config.font_size, shared::MAX_FONT_SIZE);
    }

    #[test]
    fn scripts_escape_the_family_name() {
        let config = AppearanceConfig {
            font_family: "A B".into(),
            font_size: 16.0,
            theme: "dark".into(),
        };
        assert_eq!(
            apply_script(&config),
            r#"setAppearance({"family":"A B","size":16.0,"theme":"dark"})"#
        );
    }

    #[test]
    fn theme_is_read_and_unknown_values_become_auto() {
        assert_eq!(parse(br#"{"appearance":{"theme":"dark"}}"#).theme, "dark");
        assert_eq!(parse(br#"{"appearance":{"theme":"neon"}}"#).theme, "auto");
        assert_eq!(parse(b"{}").theme, "auto");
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
