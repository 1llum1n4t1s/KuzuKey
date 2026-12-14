//! client が使う設定（変換の動作とキーの割り当て）。
//!
//! この DLL は全アプリに読み込まれるので、設定は読むだけで、読めなければ既定値にする。
//! AppContainer のアプリ（ストアアプリ、Windows の検索など）は `settings.json` を読めないので、
//! まず server に尋ね（server が読む）、尋ねられなければ（server が動いていないなど）ファイルを読む。

use std::{
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

use shared::KeyConfig;

use super::{ipc_service::IPCService, keymap};

/// 尋ねた結果を使い回す時間。全アプリのキー入力のたびには尋ねない
const CACHE_LIFETIME: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct ClientConfig {
    pub live_conversion: bool,
    pub keys: KeyConfig,
    /// server が左文脈を使わないので、送らなくてよい
    pub skip_context: bool,
    /// このアプリの最初の入力モードが「ひらがな」
    pub start_in_kana: bool,
    /// server から受け取った（false は、尋ねられなかったときの代わりの値）
    pub from_server: bool,
}

static CACHE: Mutex<Option<(Instant, ClientConfig)>> = Mutex::new(None);

/// 今の設定。設定アプリでの変更は、数秒以内に反映される。
pub fn get(ipc_service: &mut IPCService) -> ClientConfig {
    if let Ok(cache) = CACHE.lock() {
        if let Some((at, config)) = cache.as_ref() {
            if at.elapsed() < CACHE_LIFETIME {
                return config.clone();
            }
        }
    }

    let config = match ipc_service.get_client_config() {
        Ok(response) => ClientConfig {
            live_conversion: response.live_conversion,
            keys: keymap::parse_keys_json(&response.keys_json),
            skip_context: response.skip_context,
            start_in_kana: response.start_in_kana,
            from_server: true,
        },
        Err(error) => {
            tracing::warn!("Failed to get the config from the server: {error}");
            ClientConfig {
                live_conversion: live_conversion(),
                keys: keymap::load(),
                // server が文脈を使うか分からないときは送る
                skip_context: false,
                start_in_kana: false,
                from_server: false,
            }
        }
    };
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some((Instant::now(), config.clone()));
    }
    config
}

/// この DLL を読み込んだアプリの exe 名。分からなければ空。
pub fn app_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

/// ライブ変換（入力しながら変換結果を表示する）を使うか。既定は使う。
pub fn live_conversion() -> bool {
    std::env::var_os("APPDATA")
        .map(|appdata| PathBuf::from(appdata).join("KuzuKey").join("settings.json"))
        .and_then(|path| std::fs::read(path).ok())
        .is_none_or(|bytes| parse_live_conversion(&bytes))
}

fn parse_live_conversion(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    serde_json::from_slice::<serde_json::Value>(bytes)
        .ok()
        .and_then(|value| value["input"]["live_conversion"].as_bool())
        .unwrap_or(true)
}
