//! WinHTTP でサポートサービスに JSON を POST する（Windows のプロキシの設定を使う）。

use super::{Request, Response};
use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};
use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
    WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;

const MAX_RESPONSE_BYTES: usize = 256 * 1024;

struct Base {
    secure: bool,
    host: String,
    port: u16,
}

/// 配布版では固定。デバッグビルドだけ、手元の Worker（`http://127.0.0.1:<port>`）に差し替えられる。
fn base() -> Base {
    #[cfg(debug_assertions)]
    if let Some(port) = std::env::var("KUZUKEY_SUPPORT_BASE_URL")
        .ok()
        .and_then(|url| url.strip_prefix("http://127.0.0.1:")?.parse().ok())
    {
        return Base {
            secure: false,
            host: "127.0.0.1".to_string(),
            port,
        };
    }
    Base {
        secure: true,
        host: "support.kagayoi.com".to_string(),
        port: 443,
    }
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

pub(super) fn post(request: Request) -> io::Result<Response> {
    let base = base();
    let body = request.body.to_string().into_bytes();
    let mut headers = "Content-Type: application/json\r\n".to_string();
    for (name, value) in [
        ("Authorization: Bearer ", request.token),
        ("Idempotency-Key: ", request.key),
    ] {
        let Some(value) = value else { continue };
        // サービスが返した値を、別のヘッダーに割り込ませない
        if value.chars().any(char::is_control) {
            return Err(io::Error::other("invalid header value"));
        }
        headers.push_str(name);
        headers.push_str(value);
        headers.push_str("\r\n");
    }

    let agent = wide("KuzuKey-Settings");
    let host = wide(&base.host);
    let verb = wide("POST");
    let object = wide(request.path);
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
        let handle = Handle::new(WinHttpOpenRequest(
            connection.0,
            verb.as_ptr(),
            object.as_ptr(),
            null(),
            null(),
            null(),
            if base.secure { WINHTTP_FLAG_SECURE } else { 0 },
        ))?;
        set_u32(
            &handle,
            WINHTTP_OPTION_REDIRECT_POLICY,
            WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        )?;
        let length = body.len() as u32;
        check(WinHttpSendRequest(
            handle.0,
            headers.as_ptr(),
            u32::MAX,
            body.as_ptr().cast(),
            length,
            length,
            0,
        ))?;
        check(WinHttpReceiveResponse(handle.0, null_mut()))?;

        let mut status = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        check(WinHttpQueryHeaders(
            handle.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut size,
            null_mut(),
        ))?;

        let mut response = Vec::new();
        let mut buffer = [0u8; 8 * 1024];
        loop {
            let mut read = 0u32;
            check(WinHttpReadData(
                handle.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            ))?;
            if read == 0 {
                return Ok((status, response));
            }
            response.extend_from_slice(&buffer[..read as usize]);
            if response.len() > MAX_RESPONSE_BYTES {
                return Err(io::Error::other("response is too large"));
            }
        }
    }
}

/// `Windows 10.0.26100` の形。読めなければ送らない。
pub(super) fn windows_version() -> Option<String> {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..OSVERSIONINFOW::default()
    };
    // SAFETY: 大きさを設定した構造体に書かれる。
    (unsafe { RtlGetVersion(&mut info) } == 0).then(|| {
        format!(
            "Windows {}.{}.{}",
            info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber
        )
    })
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn posts_with_headers_and_fails_on_oversize_or_refusal() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        // この変数を読むテストは他に無い。
        std::env::set_var(
            "KUZUKEY_SUPPORT_BASE_URL",
            format!("http://127.0.0.1:{port}"),
        );
        let server = std::thread::spawn(move || {
            [2, MAX_RESPONSE_BYTES + 1].map(|size| {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 1024];
                while !request.ends_with(br#"{"a":1}"#) {
                    let read = stream.read(&mut buffer).unwrap();
                    assert_ne!(read, 0);
                    request.extend_from_slice(&buffer[..read]);
                }
                let head = format!("HTTP/1.1 201 Created\r\nContent-Length: {size}\r\n\r\n");
                stream.write_all(head.as_bytes()).unwrap();
                // 大きすぎる応答は、途中で切られる
                let _ = stream.write_all(&vec![b'x'; size]);
                String::from_utf8(request).unwrap()
            })
        });
        let send = || {
            post(Request {
                path: "/api/tickets",
                token: Some("token"),
                key: Some("key"),
                body: serde_json::json!({ "a": 1 }),
            })
        };

        assert_eq!(send().unwrap(), (201, b"xx".to_vec()));
        assert!(send().is_err());
        let [first, _] = server.join().unwrap();
        assert!(first.starts_with("POST /api/tickets "));
        assert!(first.contains("Authorization: Bearer token\r\n"));
        assert!(first.contains("Idempotency-Key: key\r\n"));
        // 受け口を閉じた後は、接続できない
        assert!(send().is_err());
    }
}
