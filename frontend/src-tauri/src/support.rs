//! お問い合わせ（Kagayoi Support）。API の契約は Kagayoi.Support の `contracts/openapi.yaml` で、
//! 入力の上限と、確認コード・送り直しの扱いは同じリポジトリの .NET クライアントに合わせる。
//! 送るのは入力された内容と、アプリと Windows の版。ログは利用者が添付を選んだときだけ送る。
//! 画面の Origin はサービスが受け付けないので、通信は Rust 側で行う。

mod http;
mod logs;

use serde_json::{json, Value};
use std::sync::{Arc, Mutex, PoisonError};

const PRODUCT_ID: &str = "kuzukey";
const CATEGORIES: [&str; 5] = ["bug", "question", "feature", "billing", "other"];

const INVALID_EMAIL: &str = "正しいメールアドレスを入力してください。";
const INVALID_INPUT: &str = "必須項目を入力し、内容を確認してください。";
const INVALID_CODE: &str = "確認コードが正しくないか、期限が切れています。";
const EXPIRED: &str = "認証の期限が切れました。コードを再送してください。";
const TOO_SOON: &str = "しばらく待ってからコードを再送してください。";
const TOO_MANY: &str = "送信の回数が多すぎます。時間をおいてもう一度お試しください。";
const UNREACHABLE: &str =
    "サポートサービスに接続できませんでした。時間をおいてもう一度お試しください。";

#[derive(Default)]
struct Session {
    email: Option<String>,
    // 確認コードは一度しか使えないので、受付に失敗したら認証は持ったまま送り直す
    token: Option<String>,
    // 送り直しで二重に受け付けられないように、同じ内容には受け付けられるまで同じキーを使う。
    // サービスは本文を比べずに前の受付を返すので、直した内容には新しいキーを使う
    key: Option<(String, Value)>,
}

#[derive(Default, Clone)]
pub struct Support(Arc<Mutex<Session>>);

#[derive(serde::Deserialize)]
pub struct Inquiry {
    name: String,
    category: String,
    content: String,
    // 画面で利用者に見せた文をそのまま送る（送り直しで内容が変わらないようにする）
    logs: Option<String>,
}

struct Request<'a> {
    path: &'static str,
    token: Option<&'a str>,
    key: Option<&'a str>,
    body: Value,
}

/// 返った状態コードと本体。
type Response = (u32, Vec<u8>);
type Send<'a> = dyn FnMut(Request) -> std::io::Result<Response> + 'a;

fn send(send: &mut Send, request: Request) -> Result<Response, String> {
    send(request).map_err(|error| {
        eprintln!("Failed to reach the support service: {error}");
        UNREACHABLE.to_string()
    })
}

fn text_field(body: &[u8], pointer: &str) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let text = value.pointer(pointer)?.as_str()?;
    (!text.is_empty()).then(|| text.to_string())
}

// 上限はサービスと同じ数え方（UTF-16 の単位）
fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

fn valid_email(email: &str) -> bool {
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    length(email) <= 254
        && !email.chars().any(char::is_whitespace)
        && !local.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
}

/// 件名の欄は無いので、内容の先頭 80 文字を 1 行にする。
fn subject(content: &str) -> String {
    const MAX: usize = 80;
    let line = content.split_whitespace().collect::<Vec<_>>().join(" ");
    if length(&line) <= MAX {
        return line;
    }
    let mut used = 0;
    let mut head: String = line
        .chars()
        .take_while(|character| {
            used += character.len_utf16();
            used <= MAX
        })
        .collect();
    head.push('…');
    head
}

fn request_code(session: &mut Session, http: &mut Send, email: &str) -> Result<(), String> {
    let email = email.trim();
    if !valid_email(email) {
        return Err(INVALID_EMAIL.to_string());
    }
    let (status, _) = send(
        http,
        Request {
            path: "/api/auth/request",
            token: None,
            key: None,
            body: json!({ "email": email }),
        },
    )?;
    match status {
        200 => {
            *session = Session {
                email: Some(email.to_string()),
                ..Session::default()
            };
            Ok(())
        }
        400 => Err(INVALID_EMAIL.to_string()),
        429 => Err(TOO_SOON.to_string()),
        _ => Err(UNREACHABLE.to_string()),
    }
}

/// 確認コードで認証して、問い合わせを登録する。受付番号を返す。
fn submit(
    session: &mut Session,
    http: &mut Send,
    code: &str,
    inquiry: &Inquiry,
    app_version: &str,
    os_version: Option<String>,
    new_key: impl FnOnce() -> Result<String, String>,
) -> Result<String, String> {
    let name = inquiry.name.trim();
    let content = inquiry.content.trim();
    let diagnostics = inquiry.logs.as_deref().unwrap_or_default().trim();
    if content.is_empty()
        || length(content) > 10_000
        || length(name) > 100
        || length(diagnostics) > logs::LIMIT
        || !CATEGORIES.contains(&inquiry.category.as_str())
    {
        return Err(INVALID_INPUT.to_string());
    }
    let Some(email) = session.email.as_deref() else {
        return Err(EXPIRED.to_string());
    };

    let token = match &session.token {
        Some(token) => token.clone(),
        None => {
            let code = code.trim();
            if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err("6 桁の確認コードを入力してください。".to_string());
            }
            let (status, body) = send(
                http,
                Request {
                    path: "/api/auth/verify",
                    token: None,
                    key: None,
                    body: json!({ "email": email, "code": code }),
                },
            )?;
            match status {
                200 => {}
                401 => return Err(INVALID_CODE.to_string()),
                429 => return Err(TOO_MANY.to_string()),
                _ => return Err(UNREACHABLE.to_string()),
            }
            let token = text_field(&body, "/accessToken").ok_or(UNREACHABLE)?;
            session.token = Some(token.clone());
            token
        }
    };
    let ticket = json!({
        "productId": PRODUCT_ID,
        "customerName": (!name.is_empty()).then_some(name),
        "category": inquiry.category,
        "subject": subject(content),
        "description": content,
        "channel": "desktop",
        "appVersion": app_version,
        "osVersion": os_version,
        "locale": "ja-JP",
        "diagnostics": (!diagnostics.is_empty()).then_some(diagnostics),
    });
    let key = match &session.key {
        Some((key, sent)) if *sent == ticket => key.clone(),
        _ => {
            let key = new_key()?;
            session.key = Some((key.clone(), ticket.clone()));
            key
        }
    };

    let (status, body) = send(
        http,
        Request {
            path: "/api/tickets",
            token: Some(&token),
            key: Some(&key),
            body: ticket,
        },
    )?;
    match status {
        201 => {
            let reference = text_field(&body, "/ticket/reference").ok_or(UNREACHABLE)?;
            *session = Session::default();
            Ok(reference)
        }
        400 | 413 => Err(INVALID_INPUT.to_string()),
        401 => {
            session.token = None;
            session.key = None;
            Err(EXPIRED.to_string())
        }
        429 => Err(TOO_MANY.to_string()),
        _ => Err(UNREACHABLE.to_string()),
    }
}

fn new_key() -> Result<String, String> {
    // SAFETY: 引数は無く、作った値が返るだけ。
    unsafe { windows::Win32::System::Com::CoCreateGuid() }
        .map(|guid| format!("{guid:?}").to_ascii_lowercase())
        .map_err(|error| format!("送信の準備ができませんでした（{error}）"))
}

/// 通信を待つ間は画面を止めないよう、別のスレッドで動かす。2 重に押されても 1 つずつ扱う。
async fn with_session<T: std::marker::Send + 'static>(
    support: Support,
    action: impl FnOnce(&mut Session) -> Result<T, String> + std::marker::Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        action(&mut support.0.lock().unwrap_or_else(PoisonError::into_inner))
    })
    .await
    .map_err(|error| format!("送信できませんでした（{error}）"))?
}

/// メールアドレスの本人確認のコードを送る。
#[tauri::command]
pub async fn request_support_code(
    support: tauri::State<'_, Support>,
    email: String,
) -> Result<(), String> {
    with_session(support.inner().clone(), move |session| {
        request_code(session, &mut http::post, &email)
    })
    .await
}

/// 添付するログを読む。無ければ空。
#[tauri::command]
pub async fn read_support_logs() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        shared::data_dir()
            .map(|directory| logs::collect(&directory.join("logs")))
            .unwrap_or_default()
    })
    .await
    .map_err(|error| format!("ログを読めませんでした（{error}）"))
}

/// 確認コードで認証して問い合わせを送る。受付番号を返す。
#[tauri::command]
pub async fn submit_support_inquiry(
    app: tauri::AppHandle,
    support: tauri::State<'_, Support>,
    code: String,
    inquiry: Inquiry,
) -> Result<String, String> {
    let app_version = app.package_info().version.to_string();
    with_session(support.inner().clone(), move |session| {
        submit(
            session,
            &mut http::post,
            &code,
            &inquiry,
            &app_version,
            http::windows_version(),
            new_key,
        )
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inquiry() -> Inquiry {
        Inquiry {
            name: " ".to_string(),
            category: "bug".to_string(),
            content: " 1 行目\n2 行目 ".to_string(),
            logs: Some("log\n".to_string()),
        }
    }

    /// 順に `replies` を返し、送った内容を残す。
    fn server<'a>(
        replies: Vec<(u32, &'static str)>,
        log: &'a mut Vec<(&'static str, Option<String>, Value)>,
    ) -> impl FnMut(Request) -> std::io::Result<Response> + 'a {
        let mut replies = replies.into_iter();
        move |request| {
            log.push((request.path, request.key.map(str::to_string), request.body));
            let (status, body) = replies.next().expect("unexpected request");
            Ok((status, body.as_bytes().to_vec()))
        }
    }

    fn run(session: &mut Session, http: &mut Send) -> Result<String, String> {
        submit(session, http, "123456", &inquiry(), "1.0.0", None, || {
            Ok("key".to_string())
        })
    }

    #[test]
    fn retries_with_the_same_key_without_verifying_again() {
        let mut log = Vec::new();
        let mut session = Session::default();
        let mut http = server(
            vec![
                (200, "{}"),
                (200, r#"{"accessToken":"t"}"#),
                (503, ""),
                (201, r#"{"ticket":{"reference":"KGS-1"}}"#),
            ],
            &mut log,
        );
        request_code(&mut session, &mut http, " a@example.com ").unwrap();
        assert_eq!(run(&mut session, &mut http), Err(UNREACHABLE.to_string()));
        assert_eq!(run(&mut session, &mut http), Ok("KGS-1".to_string()));
        assert!(session.email.is_none() && session.token.is_none());
        drop(http);

        let paths: Vec<_> = log.iter().map(|entry| entry.0).collect();
        assert_eq!(
            paths,
            [
                "/api/auth/request",
                "/api/auth/verify",
                "/api/tickets",
                "/api/tickets"
            ]
        );
        assert_eq!(log[2].1, log[3].1);
        let ticket = &log[3].2;
        assert_eq!(ticket["productId"], "kuzukey");
        assert_eq!(ticket["customerName"], Value::Null);
        assert_eq!(ticket["subject"], "1 行目 2 行目");
        assert_eq!(ticket["description"], "1 行目\n2 行目");
        assert_eq!(ticket["diagnostics"], "log");
    }

    #[test]
    fn uses_a_new_key_for_edited_content() {
        let mut log = Vec::new();
        let mut session = Session::default();
        let mut http = server(
            vec![
                (200, "{}"),
                (200, r#"{"accessToken":"t"}"#),
                (503, ""),
                (503, ""),
            ],
            &mut log,
        );
        request_code(&mut session, &mut http, "a@example.com").unwrap();
        let mut keys = 0;
        for content in ["前の内容", "直した内容"] {
            let inquiry = Inquiry {
                content: content.to_string(),
                ..inquiry()
            };
            let result = submit(
                &mut session,
                &mut http,
                "123456",
                &inquiry,
                "1.0.0",
                None,
                || {
                    keys += 1;
                    Ok(format!("key{keys}"))
                },
            );
            assert_eq!(result, Err(UNREACHABLE.to_string()));
        }
        drop(http);
        assert_eq!(log[2].1.as_deref(), Some("key1"));
        assert_eq!(log[3].1.as_deref(), Some("key2"));
    }

    #[test]
    fn asks_for_a_new_code_when_the_session_is_rejected() {
        let mut log = Vec::new();
        let mut session = Session::default();
        let mut http = server(
            vec![
                (200, "{}"),
                (401, ""),
                (200, r#"{"accessToken":"t"}"#),
                (401, ""),
            ],
            &mut log,
        );
        assert_eq!(run(&mut session, &mut http), Err(EXPIRED.to_string()));
        request_code(&mut session, &mut http, "a@example.com").unwrap();
        assert_eq!(run(&mut session, &mut http), Err(INVALID_CODE.to_string()));
        assert_eq!(run(&mut session, &mut http), Err(EXPIRED.to_string()));
        assert!(session.token.is_none() && session.key.is_none());
    }

    #[test]
    fn keeps_the_session_when_a_new_code_cannot_be_sent() {
        let mut log = Vec::new();
        let mut session = Session::default();
        let mut http = server(vec![(200, "{}"), (503, ""), (429, "")], &mut log);
        request_code(&mut session, &mut http, "a@example.com").unwrap();
        for error in [UNREACHABLE, TOO_SOON] {
            assert_eq!(
                request_code(&mut session, &mut http, "b@example.com"),
                Err(error.to_string())
            );
        }
        assert_eq!(session.email.as_deref(), Some("a@example.com"));
    }
}
