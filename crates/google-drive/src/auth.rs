//! Google ドライブを使う許可。KuzuKey が作ったファイルだけを読み書きできる範囲を求める。
//!
//! 既定のブラウザーでログインし、`http://127.0.0.1:<空きポート>/` に戻してもらう（PKCE と state）。

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::http::{Request, Transport};
use crate::Failure;

/// 公開してよい番号。
pub const CLIENT_ID: &str =
    "354658507380-ln2a3gln23jdt8s74f94dlq62r121ntj.apps.googleusercontent.com";
pub const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
const AUTHORIZE: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
/// ログインを待つ長さ。
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const MAX_CALLBACK_BYTES: usize = 16 * 1024;

/// ビルド時に埋める値。無いビルド（手元・フォーク）では、Google ドライブを使えない。
/// 値はログにもエラーにも出さない。
pub fn client_secret() -> Option<&'static str> {
    option_env!("KUZUKEY_GOOGLE_CLIENT_SECRET").filter(|secret| !secret.is_empty())
}

pub(crate) fn base64_url(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let value = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |value, (index, byte)| {
                value | (u32::from(*byte) << (16 - 8 * index))
            });
        for index in 0..=chunk.len() {
            text.push(char::from(
                TABLE[(value >> (18 - 6 * index)) as usize & 0x3f],
            ));
        }
    }
    text
}

fn encode(value: &str) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            text.push(char::from(byte));
        } else {
            let _ = write!(text, "%{byte:02X}");
        }
    }
    text
}

fn decode(value: &str) -> String {
    let mut bytes = Vec::new();
    let mut rest = value.bytes();
    while let Some(byte) = rest.next() {
        match byte {
            b'%' => {
                let hex: Vec<u8> = rest.by_ref().take(2).collect();
                let decoded = std::str::from_utf8(&hex)
                    .ok()
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok());
                bytes.push(decoded.unwrap_or(b'%'));
            }
            b'+' => bytes.push(b' '),
            other => bytes.push(other),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(crate) fn query(parameters: &[(&str, &str)]) -> String {
    parameters
        .iter()
        .map(|(name, value)| format!("{name}={}", encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

#[derive(Deserialize)]
pub(crate) struct Token {
    pub access_token: String,
    pub expires_in: u64,
    pub refresh_token: Option<String>,
    pub scope: Option<String>,
}

pub(crate) fn request_token(
    transport: &dyn Transport,
    secret: &str,
    parameters: &[(&str, &str)],
) -> Result<Token, Failure> {
    let mut all = vec![("client_id", CLIENT_ID), ("client_secret", secret)];
    all.extend_from_slice(parameters);
    let body = query(&all);
    let response = transport
        .send(&Request {
            method: "POST",
            url: TOKEN,
            headers: vec![(
                "Content-Type",
                "application/x-www-form-urlencoded".to_string(),
            )],
            body: body.as_bytes(),
        })
        .map_err(|_| Failure::Unavailable)?;
    match response.status {
        200 => serde_json::from_slice(&response.body).map_err(|_| Failure::InvalidResponse),
        400 | 401 => Err(Failure::SignInRequired),
        _ => Err(Failure::Unavailable),
    }
}

/// 1 回のログイン。
pub struct Attempt {
    verifier: String,
    state: String,
    redirect_uri: String,
    listener: TcpListener,
}

impl Attempt {
    /// 戻り先（127.0.0.1 の空きポート）を開いて待てるようにする。
    ///
    /// # Errors
    /// 開けないとき。
    pub fn new() -> io::Result<Attempt> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        Ok(Attempt {
            verifier: crate::random_text(32)?,
            state: crate::random_text(32)?,
            redirect_uri: format!("http://127.0.0.1:{}/", listener.local_addr()?.port()),
            listener,
        })
    }

    /// ブラウザーで開く URL。
    pub fn url(&self) -> String {
        let challenge = base64_url(&Sha256::digest(self.verifier.as_bytes()));
        format!(
            "{AUTHORIZE}?{}",
            query(&[
                ("client_id", CLIENT_ID),
                ("redirect_uri", &self.redirect_uri),
                ("response_type", "code"),
                ("scope", SCOPE),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
                ("state", &self.state),
                // 端末ごとに使うアカウントを選べるようにする
                ("prompt", "select_account consent"),
            ])
        )
    }

    /// ブラウザーが戻るのを待って、認可コードを返す。関係ない要求や state の違う要求では終わらせない。
    /// 取り消した・許可の画面で断った・時間切れのときは `None`。
    ///
    /// # Errors
    /// Google がコードを返さなかったとき（`SignInRequired`）。
    pub fn wait(
        &self,
        cancelled: &AtomicBool,
        timeout: Duration,
    ) -> Result<Option<String>, Failure> {
        let start = Instant::now();
        while !cancelled.load(Ordering::SeqCst) && start.elapsed() < timeout {
            let Ok((stream, _)) = self.listener.accept() else {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            if let Some(result) = self.answer(stream) {
                return result;
            }
        }
        Ok(None)
    }

    fn answer(&self, mut stream: TcpStream) -> Option<Result<Option<String>, Failure>> {
        stream.set_nonblocking(false).ok()?;
        // ブラウザーが先に開いて何も送らない接続で、長く止まらない
        stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        let mut request = Vec::new();
        let mut buffer = [0_u8; 1024];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            let read = stream.read(&mut buffer).ok()?;
            if read == 0 || request.len() > MAX_CALLBACK_BYTES {
                return None;
            }
            request.extend_from_slice(&buffer[..read]);
        }
        let request = String::from_utf8_lossy(&request);
        let target = request
            .strip_prefix("GET ")
            .and_then(|rest| rest.split_whitespace().next());
        let parameters: Vec<(&str, String)> = target
            .and_then(|target| target.strip_prefix("/?"))
            .map(|query| {
                query
                    .split('&')
                    .filter_map(|pair| pair.split_once('='))
                    .map(|(name, value)| (name, decode(value)))
                    .collect()
            })
            .unwrap_or_default();
        let value = |name: &str| {
            parameters
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.clone())
        };
        if value("state").as_deref() != Some(self.state.as_str()) {
            respond(&mut stream, "404 Not Found", "");
            return None;
        }
        respond(
            &mut stream,
            "200 OK",
            "<!doctype html><meta charset=\"utf-8\"><title>KuzuKey</title><p>KuzuKey に戻ってください。このタブは閉じてかまいません。</p>",
        );
        if value("error").as_deref() == Some("access_denied") {
            return Some(Ok(None));
        }
        Some(value("code").map(Some).ok_or(Failure::SignInRequired))
    }

    /// 認可コードを、保存する許可（リフレッシュトークン）に換える。
    ///
    /// # Errors
    /// 換えられない・ドライブの範囲が許可されていないとき。
    pub fn finish(
        &self,
        transport: &dyn Transport,
        secret: &str,
        code: &str,
    ) -> Result<String, Failure> {
        let token = request_token(
            transport,
            secret,
            &[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("code_verifier", &self.verifier),
                ("redirect_uri", &self.redirect_uri),
            ],
        )?;
        if !token
            .scope
            .is_some_and(|scope| scope.split(' ').any(|granted| granted == SCOPE))
        {
            return Err(Failure::SignInRequired);
        }
        token.refresh_token.ok_or(Failure::InvalidResponse)
    }
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Scripted;

    #[test]
    fn base64_url_has_no_padding() {
        assert_eq!(base64_url(b""), "");
        assert_eq!(base64_url(b"f"), "Zg");
        assert_eq!(base64_url(b"fo"), "Zm8");
        assert_eq!(base64_url(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn authorization_url_asks_only_for_files_made_by_the_app() {
        let attempt = Attempt::new().unwrap();
        let url = attempt.url();
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        assert!(url.contains(&format!("client_id={CLIENT_ID}&")));
        assert!(url.contains("scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive.file&"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A"));
        assert!(url.contains(&format!("state={}", attempt.state)));
        assert!(url.ends_with("prompt=select_account%20consent"));
        let challenge = base64_url(&Sha256::digest(attempt.verifier.as_bytes()));
        assert_eq!(challenge.len(), 43);
        assert!(url.contains(&format!("code_challenge={challenge}&")));
        assert!(!url.contains(&attempt.verifier));
    }

    fn get(uri: &str, target: &str) -> String {
        let address = uri.trim_start_matches("http://").trim_end_matches('/');
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .write_all(format!("GET {target} HTTP/1.1\r\nHost: {address}\r\n\r\n").as_bytes())
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn loopback_waits_for_the_request_with_the_matching_state() {
        let attempt = Attempt::new().unwrap();
        let (uri, state) = (attempt.redirect_uri.clone(), attempt.state.clone());
        let browser = std::thread::spawn(move || {
            [
                "/favicon.ico".to_string(),
                "/?state=other&code=bad".to_string(),
                "/?code=bad".to_string(),
                format!("/?state={state}&code=4%2Fabc"),
            ]
            .map(|target| get(&uri, &target))
        });
        let code = attempt.wait(&AtomicBool::new(false), Duration::from_secs(20));
        assert_eq!(code, Ok(Some("4/abc".to_string())));
        let responses = browser.join().unwrap();
        assert!(responses[..3]
            .iter()
            .all(|response| response.starts_with("HTTP/1.1 404")));
        assert!(responses[3].contains("KuzuKey に戻ってください"));
    }

    #[test]
    fn loopback_ends_on_refusal_cancellation_and_timeout() {
        let attempt = Attempt::new().unwrap();
        assert_eq!(
            attempt.wait(&AtomicBool::new(true), Duration::from_secs(20)),
            Ok(None)
        );
        assert_eq!(
            attempt.wait(&AtomicBool::new(false), Duration::from_millis(10)),
            Ok(None)
        );
        for (error, expected) in [
            ("access_denied", Ok(None)),
            ("server_error", Err(Failure::SignInRequired)),
        ] {
            let (uri, state) = (attempt.redirect_uri.clone(), attempt.state.clone());
            let browser =
                std::thread::spawn(move || get(&uri, &format!("/?error={error}&state={state}")));
            assert_eq!(
                attempt.wait(&AtomicBool::new(false), Duration::from_secs(20)),
                expected
            );
            browser.join().unwrap();
        }
    }

    #[test]
    fn the_code_is_exchanged_and_the_scope_is_checked() {
        let attempt = Attempt::new().unwrap();
        let granted = format!(
            r#"{{"access_token":"a","expires_in":3600,"refresh_token":"r","scope":"{SCOPE}"}}"#
        );
        let server = Scripted::new(200, &granted);
        assert_eq!(attempt.finish(&server, "s", "4/abc"), Ok("r".to_string()));
        let body = server.bodies().remove(0);
        assert!(body.contains("code=4%2Fabc"));
        assert!(body.contains(&format!("code_verifier={}", attempt.verifier)));
        assert!(body.contains("client_secret=s"));

        let other = Scripted::new(
            200,
            r#"{"access_token":"a","expires_in":3600,"refresh_token":"r","scope":"email"}"#,
        );
        assert_eq!(
            attempt.finish(&other, "s", "c"),
            Err(Failure::SignInRequired)
        );
        let refused = Scripted::new(400, r#"{"error":"invalid_grant"}"#);
        assert_eq!(
            attempt.finish(&refused, "s", "c"),
            Err(Failure::SignInRequired)
        );
    }
}
