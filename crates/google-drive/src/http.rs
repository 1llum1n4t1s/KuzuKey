//! WinHTTP の https 通信（Windows のプロキシの設定を使う）。リダイレクトはたどらない。

use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
    WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_LOCATION,
    WINHTTP_QUERY_STATUS_CODE,
};

/// 応答の本文の上限。同期するファイル（64 MiB まで）が入る大きさ。
const MAX_RESPONSE_BYTES: usize = user_dictionary_sync::format::MAX_FILE_BYTES as usize + 1;

#[derive(Debug)]
pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: Vec<(&'a str, String)>,
    pub body: &'a [u8],
}

#[derive(Debug, Clone, Default)]
pub struct Response {
    pub status: u32,
    pub body: Vec<u8>,
    pub location: Option<String>,
}

/// 通信の口。テストでは偽物に差し替える。
pub trait Transport: Send + Sync {
    /// # Errors
    /// 送れない・応答を受け取れないとき。状態コードが失敗でも `Ok`。
    fn send(&self, request: &Request<'_>) -> io::Result<Response>;
}

/// `https://host/path?query` を、ホストとそれより後に分ける。ポートや利用者名の付いたものは使わない。
pub(crate) fn split(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let plain = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    (plain && path.starts_with('/')).then_some((host, path))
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

#[derive(Debug, Default, Clone, Copy)]
pub struct WinHttp;

impl Transport for WinHttp {
    fn send(&self, request: &Request<'_>) -> io::Result<Response> {
        let (host, path) = split(request.url).ok_or_else(|| io::Error::other("bad URL"))?;
        let mut headers = String::new();
        for (name, value) in &request.headers {
            // 応答から得た値を、別のヘッダーに割り込ませない
            if value.chars().any(char::is_control) {
                return Err(io::Error::other("invalid header value"));
            }
            headers.push_str(name);
            headers.push_str(": ");
            headers.push_str(value);
            headers.push_str("\r\n");
        }
        let length = u32::try_from(request.body.len()).map_err(io::Error::other)?;
        let agent = wide("KuzuKey");
        let host = wide(host);
        let verb = wide(request.method);
        let object = wide(path);
        let headers = wide(&headers);

        // SAFETY: 文字列は NUL 終端で、本体とともに呼び出しの間は生きている。ハンドルは Handle が閉じる。
        unsafe {
            let session = Handle::new(WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            ))?;
            check(WinHttpSetTimeouts(
                session.0, 10_000, 10_000, 30_000, 30_000,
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
            let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
            let handle = Handle::new(WinHttpOpenRequest(
                connection.0,
                verb.as_ptr(),
                object.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE,
            ))?;
            set_u32(
                &handle,
                WINHTTP_OPTION_REDIRECT_POLICY,
                WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
            )?;
            check(WinHttpSendRequest(
                handle.0,
                if request.headers.is_empty() {
                    null()
                } else {
                    headers.as_ptr()
                },
                if request.headers.is_empty() {
                    0
                } else {
                    u32::MAX
                },
                if length == 0 {
                    null()
                } else {
                    request.body.as_ptr().cast()
                },
                length,
                length,
                0,
            ))?;
            check(WinHttpReceiveResponse(handle.0, null_mut()))?;

            let mut status = 0_u32;
            let mut size = std::mem::size_of::<u32>() as u32;
            check(WinHttpQueryHeaders(
                handle.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status as *mut u32).cast(),
                &mut size,
                null_mut(),
            ))?;
            let mut location = [0_u16; 4096];
            let mut size = std::mem::size_of_val(&location) as u32;
            let location = (WinHttpQueryHeaders(
                handle.0,
                WINHTTP_QUERY_LOCATION,
                null(),
                location.as_mut_ptr().cast(),
                &mut size,
                null_mut(),
            ) != 0)
                .then(|| String::from_utf16_lossy(&location[..size as usize / 2]));

            let mut body = Vec::new();
            let mut buffer = [0_u8; 16 * 1024];
            loop {
                let mut read = 0_u32;
                check(WinHttpReadData(
                    handle.0,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut read,
                ))?;
                if read == 0 {
                    return Ok(Response {
                        status,
                        body,
                        location,
                    });
                }
                body.extend_from_slice(&buffer[..read as usize]);
                if body.len() > MAX_RESPONSE_BYTES {
                    return Err(io::Error::other("response is too large"));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_https_urls_are_used() {
        assert_eq!(
            split("https://www.googleapis.com/a?b=1"),
            Some(("www.googleapis.com", "/a?b=1"))
        );
        for url in [
            "http://www.googleapis.com/a",
            "https://user@www.googleapis.com/a",
            "https://www.googleapis.com:8443/a",
            "https://www.googleapis.com",
        ] {
            assert_eq!(split(url), None, "{url}");
        }
    }
}
