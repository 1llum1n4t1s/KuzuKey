use std::{
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

use shared::{proto::RewriteStyle, KeyConfig};

use super::{ipc_service::IPCService, keymap};

const CACHE_LIFETIME: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct ClientConfig {
    pub live_conversion: bool,
    pub keys: KeyConfig,
    pub context_at_start: bool,
    pub rewrite: bool,
    pub rewrite_button: bool,
    pub translate_to: RewriteStyle,
    pub theme: String,
    pub font_family: String,
    pub bold: bool,
    pub start_in_kana: bool,
    pub from_server: bool,
}

static CACHE: Mutex<Option<(Instant, ClientConfig)>> = Mutex::new(None);

fn lock_cache() -> MutexGuard<'static, Option<(Instant, ClientConfig)>> {
    CACHE.lock().unwrap_or_else(|poisoned| {
        CACHE.clear_poison();
        poisoned.into_inner()
    })
}

pub fn get(ipc_service: &mut IPCService) -> ClientConfig {
    {
        let cache = lock_cache();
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
            context_at_start: response.context_at_start,
            rewrite: response.rewrite,
            rewrite_button: response.rewrite_button,
            translate_to: response.translate_to(),
            theme: response.theme,
            font_family: response.font_family,
            bold: response.bold,
            start_in_kana: response.start_in_kana,
            from_server: true,
        },
        Err(error) => {
            tracing::warn!("Failed to get the config from the server: {error}");
            let previous = lock_cache().as_ref().map(|(_, config)| config.clone());
            from_file(previous)
        }
    };
    {
        let mut cache = lock_cache();
        *cache = Some((Instant::now(), config.clone()));
    }
    config
}

pub fn last() -> ClientConfig {
    let cached = lock_cache().as_ref().map(|(_, config)| config.clone());
    cached.unwrap_or_else(|| from_file(None))
}

fn from_file(previous: Option<ClientConfig>) -> ClientConfig {
    let bytes = shared::settings_path().and_then(|path| std::fs::read(path).ok());
    let (live_conversion, keys) = file_or_previous(bytes.as_deref(), previous);
    ClientConfig {
        live_conversion,
        keys,
        context_at_start: false,
        rewrite: false,
        rewrite_button: false,
        translate_to: RewriteStyle::English,
        theme: String::new(),
        font_family: String::new(),
        bold: false,
        start_in_kana: false,
        from_server: false,
    }
}

const BUTTON_RECHECK: Duration = Duration::from_secs(30);

pub fn button_ruled_out() -> bool {
    lock_cache().as_ref().is_some_and(|(at, config)| {
        !(config.rewrite && config.rewrite_button) && at.elapsed() < BUTTON_RECHECK
    })
}

pub fn app_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

fn file_or_previous(bytes: Option<&[u8]>, previous: Option<ClientConfig>) -> (bool, KeyConfig) {
    match (bytes, previous) {
        (None, Some(previous)) => (previous.live_conversion, previous.keys),
        (bytes, _) => parse_file(bytes),
    }
}

fn parse_file(bytes: Option<&[u8]>) -> (bool, KeyConfig) {
    let value = bytes.and_then(shared::parse_settings_json);
    let live_conversion = value
        .as_ref()
        .and_then(|value| value.pointer("/input/live_conversion")?.as_bool())
        .unwrap_or(true);
    (live_conversion, keymap::keys_from(value.as_ref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_settings_fall_back_to_defaults() {
        assert_eq!(parse_file(None), (true, KeyConfig::default()));
        assert_eq!(parse_file(Some(b"not json")), (true, KeyConfig::default()));
        assert_eq!(
            parse_file(Some(br#"{"keys":5}"#)),
            (true, KeyConfig::default())
        );
        let previous = ClientConfig {
            live_conversion: false,
            ..from_file(None)
        };
        assert!(!file_or_previous(None, Some(previous.clone())).0);
        assert!(file_or_previous(Some(b"{}"), Some(previous)).0);
        assert!(file_or_previous(None, None).0);
        let bom = b"\xef\xbb\xbf{\"keys\":{\"custom\":true},\"input\":{\"live_conversion\":false}}";
        let (live_conversion, keys) = parse_file(Some(bom));
        assert!(!live_conversion);
        assert!(keys.custom);
    }
}
