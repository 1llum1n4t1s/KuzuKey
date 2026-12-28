//! WinHTTP でモデルを取得する。自動アップデート（update-feed）の取得は配信元に固定して昇格した launcher が使うので、
//! 緩めずに別に持つ。こちらはリダイレクトに従う（https から http へは従わない）。

use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_FLAG_SECURE, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
    WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3, WINHTTP_OPTION_REDIRECT_POLICY,
    WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP, WINHTTP_OPTION_SECURE_PROTOCOLS,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_CONTENT_RANGE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};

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

/// `http[s]://host[:port]/path` を分ける。(TLS, host, port, path)
fn split(url: &str) -> Option<(bool, &str, u16, &str)> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None => (false, url.strip_prefix("http://")?),
    };
    let slash = rest.find('/')?;
    let (authority, path) = rest.split_at(slash);
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (authority, if secure { 443 } else { 80 }),
    };
    Some((secure, host, port, path))
}

/// 応答。本体は `read` で順に読む。
pub(crate) struct Response {
    // 閉じる順（要求、接続、セッション）に並べる
    request: Handle,
    _connection: Handle,
    _session: Handle,
    pub status: u32,
    pub content_range: Option<String>,
    pub content_length: Option<u64>,
}

/// 応答ヘッダーを文字列で読む。無ければ `None`。
///
/// # Safety
/// `request` は応答を受け取った後の要求のハンドル。
unsafe fn header(request: &Handle, query: u32) -> Option<String> {
    let mut value = [0u16; 128];
    let mut size = std::mem::size_of_val(&value) as u32;
    // SAFETY: 書き込み先は呼び出しの間だけ使い、大きさは size で伝える。
    let found = unsafe {
        WinHttpQueryHeaders(
            request.0,
            query,
            null(),
            value.as_mut_ptr().cast(),
            &mut size,
            null_mut(),
        )
    } != 0;
    found.then(|| String::from_utf16_lossy(&value[..size as usize / 2]))
}

impl io::Read for Response {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut read = 0u32;
        let length = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: buffer は呼び出しの間だけ書き込まれ、長さは buffer を超えない。
        check(unsafe {
            WinHttpReadData(
                self.request.0,
                buffer.as_mut_ptr().cast(),
                length,
                &mut read,
            )
        })?;
        Ok(read as usize)
    }
}

/// `url` を GET する。`start` が 0 でなければ、その位置からの `Range` を付ける。
pub(crate) fn get(url: &str, start: u64) -> io::Result<Response> {
    let (secure, host, port, path) = split(url).ok_or_else(|| io::Error::other("bad URL"))?;
    let agent = wide("KuzuKey");
    let host = wide(host);
    let verb = wide("GET");
    let object = wide(path);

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

        let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            verb.as_ptr(),
            object.as_ptr(),
            null(),
            null(),
            null(),
            if secure { WINHTTP_FLAG_SECURE } else { 0 },
        ))?;
        set_u32(
            &request,
            WINHTTP_OPTION_REDIRECT_POLICY,
            WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
        )?;
        if start > 0 {
            let header = wide(&format!("Range: bytes={start}-"));
            check(WinHttpAddRequestHeaders(
                request.0,
                header.as_ptr(),
                u32::MAX,
                WINHTTP_ADDREQ_FLAG_ADD,
            ))?;
        }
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
        let content_range = header(&request, WINHTTP_QUERY_CONTENT_RANGE);
        // 4 GiB を超えうるので、数値の指定（32 ビット）ではなく文字列で読む
        let content_length = header(&request, WINHTTP_QUERY_CONTENT_LENGTH)
            .and_then(|value| value.trim().parse().ok());
        Ok(Response {
            request,
            _connection: connection,
            _session: session,
            status,
            content_range,
            content_length,
        })
    }
}
