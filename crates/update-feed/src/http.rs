//! WinHTTP で配信元から取得する。

use crate::feed::{parse_latest, Feed, LATEST_PATH, MAX_LATEST_BYTES};
use std::ffi::c_void;
use std::io::{self, Write};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
    WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

/// 配信元。
pub struct Base {
    secure: bool,
    host: String,
    port: u16,
    prefix: String,
}

/// 通常のビルドでは固定。`update-test` のときだけ、環境変数 `KUZUKEY_UPDATE_BASE_URL` で差し替えられる。
pub fn base() -> Base {
    #[cfg(feature = "update-test")]
    {
        if let Some(base) = std::env::var("KUZUKEY_UPDATE_BASE_URL")
            .ok()
            .and_then(|url| parse_test_base(&url))
        {
            return base;
        }
    }
    Base {
        secure: true,
        host: "kuzukey.kagayoi.com".to_string(),
        port: 443,
        prefix: String::new(),
    }
}

/// `https://host[:port][/prefix]` か `http://127.0.0.1[:port][/prefix]`。
#[cfg(feature = "update-test")]
fn parse_test_base(url: &str) -> Option<Base> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None => (false, url.strip_prefix("http://")?),
    };
    let (authority, prefix) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (authority, if secure { 443 } else { 80 }),
    };
    if host.is_empty() || (!secure && host != "127.0.0.1") {
        return None;
    }
    let prefix = prefix.trim_end_matches('/');
    Some(Base {
        secure,
        host: host.to_string(),
        port,
        prefix: if prefix.is_empty() {
            String::new()
        } else {
            format!("/{prefix}")
        },
    })
}

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> io::Result<Handle> {
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Handle(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: new で確かめた、このハンドルの持ち主だけが閉じる。
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn set_u32(handle: &Handle, option: u32, value: u32) -> io::Result<()> {
    // SAFETY: 値は呼び出しの間だけ参照される 4 バイト。
    check(unsafe {
        WinHttpSetOption(
            handle.0,
            option,
            (&value as *const u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    })
}

/// 配信元の最新版の情報を取得して読む。`Ok(None)` は、取得できたが読めない内容。
pub fn latest(base: &Base) -> io::Result<Option<Feed>> {
    let mut body = Vec::new();
    get(base, LATEST_PATH, MAX_LATEST_BYTES, &mut body)?;
    Ok(parse_latest(&body))
}

/// `path` を GET して `sink` に書く。200 以外と、`limit` バイトを超える本体は失敗にする。
pub fn get(base: &Base, path: &str, limit: u64, sink: &mut dyn Write) -> io::Result<()> {
    let agent = wide("KuzuKey-Updater");
    let host = wide(&base.host);
    let verb = wide("GET");
    let object = wide(&format!("{}/{path}", base.prefix));

    // SAFETY: 文字列は NUL 終端で、呼び出しの間は生きている。ハンドルは Handle が閉じる。
    unsafe {
        let session = Handle::new(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        check(WinHttpSetTimeouts(
            session.0, 30_000, 30_000, 30_000, 60_000,
        ))?;
        // TLS 1.3 を知らない Windows では指定そのものが失敗するので、そのときは 1.2 だけにする。
        set_u32(
            &session,
            WINHTTP_OPTION_SECURE_PROTOCOLS,
            WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
        )
        .or_else(|_| {
            set_u32(
                &session,
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
            )
        })?;

        let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), base.port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            verb.as_ptr(),
            object.as_ptr(),
            null(),
            null(),
            null(),
            if base.secure { WINHTTP_FLAG_SECURE } else { 0 },
        ))?;
        set_u32(
            &request,
            WINHTTP_OPTION_REDIRECT_POLICY,
            WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        )?;
        check(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
        check(WinHttpReceiveResponse(request.0, null_mut()))?;

        let mut status = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        check(WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut size,
            null_mut(),
        ))?;
        if status != 200 {
            return Err(io::Error::other(format!("HTTP {status}")));
        }

        let mut buffer = vec![0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let mut read = 0u32;
            check(WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            ))?;
            if read == 0 {
                return Ok(());
            }
            total += u64::from(read);
            if total > limit {
                return Err(io::Error::other("response is too large"));
            }
            sink.write_all(&buffer[..read as usize])?;
        }
    }
}

#[cfg(all(test, not(feature = "update-test")))]
mod tests {
    use super::*;

    #[test]
    fn base_url_override_is_compiled_out_of_production_builds() {
        // この変数を読むテストは他に無い。
        std::env::set_var("KUZUKEY_UPDATE_BASE_URL", "http://127.0.0.1:1");
        let base = base();
        assert!(base.secure);
        assert_eq!(
            (base.host.as_str(), base.port),
            ("kuzukey.kagayoi.com", 443)
        );
        assert_eq!(base.prefix, "");
    }
}
