//! テスト用の偽の Google。通信の口（`Transport`）を差し替えて使う。

use std::collections::HashSet;
use std::io;
use std::sync::{Mutex, MutexGuard};

use serde_json::{json, Value};

use crate::http::{Request, Response, Transport};
use crate::sync::md5_hex;

fn respond(status: u32, body: impl Into<Vec<u8>>) -> Response {
    Response {
        status,
        body: body.into(),
        location: None,
    }
}

/// いつも同じ応答を返して、届いた本文を覚える。
pub struct Scripted {
    response: Response,
    bodies: Mutex<Vec<String>>,
}

impl Scripted {
    pub fn new(status: u32, body: &str) -> Scripted {
        Scripted {
            response: respond(status, body),
            bodies: Mutex::default(),
        }
    }

    pub fn bodies(&self) -> Vec<String> {
        std::mem::take(&mut self.bodies.lock().unwrap())
    }
}

impl Transport for Scripted {
    fn send(&self, request: &Request<'_>) -> io::Result<Response> {
        self.bodies
            .lock()
            .unwrap()
            .push(String::from_utf8_lossy(request.body).into_owned());
        Ok(self.response.clone())
    }
}

#[derive(Clone)]
struct File {
    id: String,
    name: String,
    mark: String,
    trashed: bool,
    data: Vec<u8>,
}

#[derive(Default)]
struct State {
    /// 新しく書いたものほど後ろ
    files: Vec<File>,
    next: u32,
    sessions: Vec<String>,
    requests: Vec<String>,
    token_requests: u32,
    reject_access: u32,
    page_size: usize,
    location: Option<String>,
    unreadable: HashSet<String>,
    fail_uploads: Option<u32>,
    fail_renames: bool,
    offline: bool,
}

/// 端末どうしで共有する偽のドライブ。
#[derive(Default)]
pub struct FakeDrive(Mutex<State>);

impl FakeDrive {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    pub fn put(&self, name: &str, data: &[u8]) -> String {
        let mut state = self.state();
        state.next += 1;
        let id = format!("id{}", state.next);
        state.files.push(File {
            id: id.clone(),
            name: name.to_string(),
            mark: "user-dictionary".to_string(),
            trashed: false,
            data: data.to_vec(),
        });
        id
    }

    pub fn trash(&self, id: &str) {
        for file in &mut self.state().files {
            if file.id == id {
                file.trashed = true;
            }
        }
    }

    pub fn restore(&self, id: &str) {
        for file in &mut self.state().files {
            if file.id == id {
                file.trashed = false;
            }
        }
    }

    pub fn replace(&self, id: &str, data: Vec<u8>) {
        for file in &mut self.state().files {
            if file.id == id {
                file.data.clone_from(&data);
            }
        }
    }

    pub fn rename(&self, id: &str, name: &str) {
        for file in &mut self.state().files {
            if file.id == id {
                file.name = name.to_string();
            }
        }
    }

    pub fn remove(&self, id: &str) {
        self.state().files.retain(|file| file.id != id);
    }

    /// 今あるファイルの（番号、名前、中身）。
    pub fn files(&self) -> Vec<(String, String, Vec<u8>)> {
        self.state()
            .files
            .iter()
            .filter(|file| file.mark == "user-dictionary" && !file.trashed)
            .map(|file| (file.id.clone(), file.name.clone(), file.data.clone()))
            .collect()
    }

    pub fn folders(&self) -> usize {
        let state = self.state();
        state
            .files
            .iter()
            .filter(|file| file.mark != "user-dictionary")
            .count()
    }

    /// いちばん上のフォルダーの（番号、名前）。
    pub fn root(&self) -> (String, String) {
        let state = self.state();
        let mut roots = state.files.iter().filter(|file| file.mark == "root-folder");
        let root = roots.next().unwrap();
        assert!(roots.next().is_none());
        (root.id.clone(), root.name.clone())
    }

    pub fn fail_renames(&self, fail: bool) {
        self.state().fail_renames = fail;
    }

    pub fn reject_access(&self, count: u32) {
        self.state().reject_access = count;
    }

    pub fn page_size(&self, size: usize) {
        self.state().page_size = size;
    }

    pub fn location(&self, location: &str) {
        self.state().location = Some(location.to_string());
    }

    pub fn unreadable(&self, id: &str, unreadable: bool) {
        let mut state = self.state();
        if unreadable {
            state.unreadable.insert(id.to_string());
        } else {
            state.unreadable.remove(id);
        }
    }

    pub fn fail_uploads(&self, status: Option<u32>) {
        self.state().fail_uploads = status;
    }

    pub fn offline(&self, offline: bool) {
        self.state().offline = offline;
    }

    pub fn token_requests(&self) -> u32 {
        self.state().token_requests
    }

    pub fn sent_nothing_to(&self, method: &str) -> bool {
        !self
            .state()
            .requests
            .iter()
            .any(|request| request.starts_with(method))
    }

    /// 覚えた要求（メソッドと URL）を取り出す。トークンの要求は含まない。
    pub fn take_requests(&self) -> Vec<String> {
        std::mem::take(&mut self.state().requests)
    }
}

fn parameter(url: &str, name: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    let value = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)?
        .1;
    Some(value.replace("%20", " ").replace("%27", "'"))
}

impl Transport for FakeDrive {
    fn send(&self, request: &Request<'_>) -> io::Result<Response> {
        let mut state = self.state();
        if state.offline {
            return Err(io::Error::other("offline"));
        }
        if request.url.ends_with("/token") {
            state.token_requests += 1;
            return Ok(respond(200, r#"{"access_token":"a","expires_in":3600}"#));
        }
        state
            .requests
            .push(format!("{} {}", request.method, request.url));
        if state.reject_access > 0 {
            state.reject_access -= 1;
            return Ok(respond(401, ""));
        }
        let path = request.url.split('?').next().unwrap_or_default();
        let path = path.trim_start_matches("https://www.googleapis.com");
        Ok(match (request.method, path) {
            ("GET", "/drive/v3/files") => {
                let query = parameter(request.url, "q").unwrap();
                let found: Vec<Value> = state
                    .files
                    .iter()
                    .rev()
                    .filter(|file| {
                        !file.trashed && query.contains(&format!("value%3D'{}'", file.mark))
                    })
                    .map(|file| {
                        json!({
                            "id": file.id,
                            "name": file.name,
                            "size": file.data.len().to_string(),
                            "md5Checksum": md5_hex(&file.data),
                        })
                    })
                    .collect();
                let start: usize =
                    parameter(request.url, "pageToken").map_or(0, |token| token.parse().unwrap());
                let size = if state.page_size == 0 {
                    1000
                } else {
                    state.page_size
                };
                let end = (start + size).min(found.len());
                let mut body = json!({ "files": found[start..end] });
                if end < found.len() {
                    body["nextPageToken"] = json!(end.to_string());
                }
                respond(200, body.to_string())
            }
            ("GET", path) => {
                let id = path.trim_start_matches("/drive/v3/files/");
                if state.unreadable.contains(id) {
                    respond(503, "")
                } else {
                    match state.files.iter().find(|file| file.id == id) {
                        Some(file) => respond(200, file.data.clone()),
                        None => respond(404, ""),
                    }
                }
            }
            ("POST", "/drive/v3/files") | ("POST", "/upload/drive/v3/files") => {
                if let Some(status) = state.fail_uploads {
                    return Ok(respond(status, ""));
                }
                let metadata: Value = serde_json::from_slice(request.body).unwrap();
                state.next += 1;
                let file = File {
                    id: format!("id{}", state.next),
                    name: metadata["name"].as_str().unwrap().to_string(),
                    mark: metadata["properties"]["kuzukey"]
                        .as_str()
                        .unwrap()
                        .to_string(),
                    trashed: false,
                    data: Vec::new(),
                };
                if path.starts_with("/upload") {
                    state
                        .sessions
                        .push(serde_json::to_string(&(&file.id, &file.name)).unwrap());
                    self.session(&state, state.sessions.len() - 1)
                } else {
                    let body = json!({ "id": file.id }).to_string();
                    state.files.push(file);
                    respond(200, body)
                }
            }
            ("PATCH", path) if path.starts_with("/drive/") => {
                if state.fail_renames {
                    return Ok(respond(503, ""));
                }
                let id = path.trim_start_matches("/drive/v3/files/");
                let metadata: Value = serde_json::from_slice(request.body).unwrap();
                match state.files.iter_mut().find(|file| file.id == id) {
                    Some(file) => {
                        file.name = metadata["name"].as_str().unwrap().to_string();
                        respond(200, json!({ "id": id }).to_string())
                    }
                    None => respond(404, ""),
                }
            }
            ("PATCH", path) => {
                if let Some(status) = state.fail_uploads {
                    return Ok(respond(status, ""));
                }
                let id = path.trim_start_matches("/upload/drive/v3/files/");
                let Some(file) = state.files.iter().find(|file| file.id == id) else {
                    return Ok(respond(404, ""));
                };
                let metadata: Value = serde_json::from_slice(request.body).unwrap();
                let name = metadata["name"].as_str().unwrap_or(&file.name);
                let session = serde_json::to_string(&(&file.id, name)).unwrap();
                state.sessions.push(session);
                self.session(&state, state.sessions.len() - 1)
            }
            ("PUT", path) => {
                let index: usize = path.trim_start_matches("/session/").parse().unwrap();
                let (id, name): (String, String) =
                    serde_json::from_str(&state.sessions[index]).unwrap();
                let mut file = match state.files.iter().position(|file| file.id == id) {
                    Some(position) => File {
                        name,
                        ..state.files.remove(position)
                    },
                    None => File {
                        id,
                        name,
                        mark: "user-dictionary".to_string(),
                        trashed: false,
                        data: Vec::new(),
                    },
                };
                file.data = request.body.to_vec();
                let body = json!({ "id": file.id, "trashed": file.trashed }).to_string();
                state.files.push(file);
                respond(200, body)
            }
            _ => respond(500, ""),
        })
    }
}

impl FakeDrive {
    fn session(&self, state: &State, index: usize) -> Response {
        Response {
            status: 200,
            body: Vec::new(),
            location: Some(
                state
                    .location
                    .clone()
                    .unwrap_or_else(|| format!("https://www.googleapis.com/session/{index}")),
            ),
        }
    }
}
