//! client が使う設定（変換の動作とキーの割り当て）。
//!
//! この DLL は全アプリに読み込まれるので、設定は読むだけで、読めなければ既定値にする。
//! AppContainer のアプリ（ストアアプリ、Windows の検索など）は `settings.json` を読めないので、
//! まず server に尋ね（server が読む）、尋ねられなければ（server が動いていないなど）ファイルを読む。

use std::{
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

use shared::{proto::RewriteStyle, KeyConfig};

use super::{ipc_service::IPCService, keymap};

/// 尋ねた結果を使い回す時間。全アプリのキー入力のたびには尋ねない
const CACHE_LIFETIME: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct ClientConfig {
    pub live_conversion: bool,
    pub keys: KeyConfig,
    /// 前後の文章は、入力を始めるときだけ送ればよい
    pub context_at_start: bool,
    /// 文章の言い換えが使える。false ならキーをアプリに通す
    pub rewrite: bool,
    /// 選択した文章の上に「言い換え」ボタンを出す
    pub rewrite_button: bool,
    /// 日本語の文章の翻訳先
    pub translate_to: RewriteStyle,
    /// 「外観」のテーマの名前（ボタンの配色に使う）
    pub theme: String,
    /// 「外観」のフォントの名前（空なら同梱のフォント）と太字（ボタンの文字に使う）
    pub font_family: String,
    pub bold: bool,
    /// このアプリの最初の入力モードが「ひらがな」
    pub start_in_kana: bool,
    /// server から受け取った（false は、尋ねられなかったときの代わりの値）
    pub from_server: bool,
}

static CACHE: Mutex<Option<(Instant, ClientConfig)>> = Mutex::new(None);

/// panic で poison になっても、キャッシュは作り直せるので使い続ける。
fn lock_cache() -> MutexGuard<'static, Option<(Instant, ClientConfig)>> {
    CACHE.lock().unwrap_or_else(|poisoned| {
        CACHE.clear_poison();
        poisoned.into_inner()
    })
}

/// 今の設定。設定アプリでの変更は、数秒以内に反映される。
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
            from_file()
        }
    };
    {
        let mut cache = lock_cache();
        *cache = Some((Instant::now(), config.clone()));
    }
    config
}

/// server に尋ねずに、最後に受け取った設定を返す。無ければファイルを読む。
pub fn last() -> ClientConfig {
    let cached = lock_cache().as_ref().map(|(_, config)| config.clone());
    cached.unwrap_or_else(from_file)
}

fn from_file() -> ClientConfig {
    let (live_conversion, keys) = load_file();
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

/// 「言い換え」ボタンを出さないと分かった（尋ねられなかった場合を含む）後、選択のたびに尋ね直さない時間
const BUTTON_RECHECK: Duration = Duration::from_secs(30);

/// 最後に得た設定から、まだ「言い換え」ボタンを出さないと言えるか。キー処理などで設定を尋ね直せば、
/// その結果に従う。
pub fn button_ruled_out() -> bool {
    lock_cache().as_ref().is_some_and(|(at, config)| {
        !(config.rewrite && config.rewrite_button) && at.elapsed() < BUTTON_RECHECK
    })
}

/// この DLL を読み込んだアプリの exe 名。分からなければ空。
pub fn app_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

/// server に尋ねられないときの代わりに、設定ファイルを 1 回だけ読んで解析する。
/// 戻り値は (ライブ変換を使うか, キーの割り当て)。読めなければ (true, 既定値)。
fn load_file() -> (bool, KeyConfig) {
    let bytes = shared::settings_path().and_then(|path| std::fs::read(path).ok());
    parse_file(bytes.as_deref())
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
        let bom = b"\xef\xbb\xbf{\"keys\":{\"custom\":true},\"input\":{\"live_conversion\":false}}";
        let (live_conversion, keys) = parse_file(Some(bom));
        assert!(!live_conversion);
        assert!(keys.custom);
    }
}
