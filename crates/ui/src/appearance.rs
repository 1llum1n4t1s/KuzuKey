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
/// 候補の文字の大きさが既定のとき、1 文字あたり何物理 px で窓の幅を見積もるか（元の 18 px / 14.4 px）。
const WIDTH_PER_EM: f32 = 1.25;

/// 配信してよい同梱フォントのファイル名（これ以外は 404 にする）。
const FONT_FILES: [&str; 2] = ["IBMPlexSansJP-Regular.woff2", "IBMPlexSansJP-Bold.woff2"];

fn settings_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("KuzuKey").join("settings.json"))
}

fn fonts_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join("fonts"))
}

/// 設定ファイルの `appearance` を読む。ファイルが無い・壊れている・項目が欠けているときは既定値で補う（書き戻さない）。
pub fn load() -> AppearanceConfig {
    settings_path()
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

/// 候補の最長の文字数から、窓の幅（物理 px）を見積もる。
pub fn candidate_width(max_chars: u32, font_size: f32) -> u32 {
    let per_char = font_size * WIDTH_PER_EM;
    let width = 120.0 + max_chars as f32 * per_char;
    (width.round() as u32).max(225)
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

/// 同梱フォントの配信。`kuzukey://` 経由で、`fonts` フォルダーの許可したファイルだけを返す。
pub fn font_protocol(
    _id: wry::WebViewId,
    request: Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    let name = request.uri().path().trim_start_matches('/');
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
    fn width_grows_with_size_and_has_a_floor() {
        assert_eq!(candidate_width(0, 14.0), 225);
        assert!(candidate_width(10, 28.0) > candidate_width(10, 14.0));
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
            let response = font_protocol(id, request(path));
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }
}
