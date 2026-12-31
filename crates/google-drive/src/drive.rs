//! Google ドライブの API。
//!
//! フォルダーやファイルの名前は重なることも、利用者が動かすこともあるので、置いた場所ではなく、
//! ファイルに付けた印（iPhone 版と同じ）で見つける。

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;

use crate::auth::{self, query};
use crate::http::{self, Request, Response, Transport};
use crate::Failure;

const API: &str = "https://www.googleapis.com/drive/v3";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";
const FOLDER_TYPE: &str = "application/vnd.google-apps.folder";
const PROPERTY: &str = "kuzukey";
const FILE_MARK: &str = "user-dictionary";
const FOLDER_MARK: &str = "user-dictionary-folder";
const ROOT_MARK: &str = "root-folder";
/// フォルダー方式が作る `KuzuKey` と重ならない名前にする（`drive.file` では、パソコンの Google ドライブのアプリが
/// 置いたフォルダーが見えず、同じ名前だと `KuzuKey (1)` ができる）。iPhone 版と同じ。
const ROOT_NAME: &str = "KuzuKey Sync";
/// 1.1.5 までの名前。
const OLD_ROOT_NAME: &str = "KuzuKey";
const JSON_TYPE: &str = "application/json; charset=UTF-8";
const MAX_PAGES: usize = 100;

#[derive(Debug, Clone, Deserialize)]
pub struct Item {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub size: Option<String>,
    #[serde(rename = "md5Checksum")]
    pub md5: Option<String>,
    #[serde(default)]
    trashed: bool,
}

#[derive(Deserialize)]
struct ItemList {
    files: Vec<Item>,
    #[serde(rename = "nextPageToken")]
    next_page_token: Option<String>,
}

/// URL に入れてよい番号か。
fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn parse<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Failure> {
    serde_json::from_slice(body).map_err(|_| Failure::InvalidResponse)
}

fn forbidden(body: &[u8]) -> Failure {
    let value: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let reasons: Vec<&str> = value["error"]["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|error| error["reason"].as_str())
        .collect();
    if reasons.contains(&"storageQuotaExceeded") {
        Failure::StorageFull
    } else if reasons.contains(&"insufficientPermissions") {
        Failure::SignInRequired
    } else {
        Failure::Unavailable
    }
}

pub struct Drive {
    transport: Arc<dyn Transport>,
    secret: String,
    refresh_token: String,
    access: Option<(String, Instant)>,
}

impl Drive {
    pub fn new(transport: Arc<dyn Transport>, secret: &str, refresh_token: &str) -> Drive {
        Drive {
            transport,
            secret: secret.to_string(),
            refresh_token: refresh_token.to_string(),
            access: None,
        }
    }

    /// ログインしているアカウント。どの端末でも同じものを選べるように、画面に出す。
    ///
    /// # Errors
    /// 通信の失敗。
    pub fn account(&mut self) -> Result<String, Failure> {
        let url = format!("{API}/about?{}", query(&[("fields", "user(emailAddress)")]));
        let response = self.perform("GET", &url, Vec::new(), &[])?;
        parse::<serde_json::Value>(&response.body)?["user"]["emailAddress"]
            .as_str()
            .map(str::to_string)
            .ok_or(Failure::InvalidResponse)
    }

    /// 同期のファイルの一覧。新しい順に並ぶ。
    ///
    /// # Errors
    /// 通信の失敗。
    pub fn files(&mut self) -> Result<Vec<Item>, Failure> {
        self.items(FILE_MARK)
    }

    /// 一覧を得た後に消えていれば `None`。
    ///
    /// # Errors
    /// 通信の失敗。
    pub fn read(&mut self, id: &str) -> Result<Option<Vec<u8>>, Failure> {
        if !is_id(id) {
            return Err(Failure::InvalidResponse);
        }
        match self.perform(
            "GET",
            &format!("{API}/files/{id}?alt=media"),
            Vec::new(),
            &[],
        ) {
            Ok(response) => Ok(Some(response.body)),
            Err(Failure::Status(404)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// 自分のファイルを書いて、その番号を返す。`id` は前に書いたファイルで、無くなっていれば作り直す。
    ///
    /// # Errors
    /// 通信の失敗。
    pub fn publish(
        &mut self,
        name: &str,
        data: &[u8],
        id: Option<&str>,
    ) -> Result<String, Failure> {
        let id = self.write(name, data, id)?;
        let _ = self.rename_old_root();
        Ok(id)
    }

    /// 前の版が作ったフォルダーを、今の名前に変える。利用者が付けた名前は変えない。
    fn rename_old_root(&mut self) -> Result<(), Failure> {
        for root in self.items(ROOT_MARK)? {
            if root.name == OLD_ROOT_NAME && is_id(&root.id) {
                self.perform(
                    "PATCH",
                    &format!("{API}/files/{}?fields=id", root.id),
                    vec![("Content-Type", JSON_TYPE.to_string())],
                    json!({ "name": ROOT_NAME }).to_string().as_bytes(),
                )?;
            }
        }
        Ok(())
    }

    fn write(&mut self, name: &str, data: &[u8], id: Option<&str>) -> Result<String, Failure> {
        if let Some(id) = id.filter(|id| is_id(id)) {
            let metadata = json!({ "name": name });
            match self.upload("PATCH", &format!("{UPLOAD}/{id}"), &metadata, data) {
                Ok(item) if !item.trashed => return Ok(item.id),
                Ok(_) | Err(Failure::Status(404)) => {}
                Err(error) => return Err(error),
            }
        }
        let folder = self.folder()?;
        let metadata = json!({
            "name": name,
            "mimeType": "application/json",
            "parents": [folder],
            "properties": { PROPERTY: FILE_MARK },
        });
        Ok(self.upload("POST", UPLOAD, &metadata, data)?.id)
    }

    fn items(&mut self, mark: &str) -> Result<Vec<Item>, Failure> {
        let condition =
            format!("properties has {{ key='{PROPERTY}' and value='{mark}' }} and trashed = false");
        let mut items = Vec::new();
        let mut page: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let mut parameters = vec![
                ("q", condition.as_str()),
                ("orderBy", "modifiedTime desc"),
                ("pageSize", "1000"),
                ("fields", "nextPageToken,files(id,name,size,md5Checksum)"),
            ];
            if let Some(page) = &page {
                parameters.push(("pageToken", page));
            }
            let url = format!("{API}/files?{}", query(&parameters));
            let list: ItemList = parse(&self.perform("GET", &url, Vec::new(), &[])?.body)?;
            items.extend(list.files);
            page = list.next_page_token;
            if page.is_none() {
                return Ok(items);
            }
        }
        Err(Failure::InvalidResponse)
    }

    fn folder(&mut self) -> Result<String, Failure> {
        if let Some(folder) = self.items(FOLDER_MARK)?.into_iter().next() {
            return Ok(folder.id);
        }
        let root = match self.items(ROOT_MARK)?.into_iter().next() {
            Some(root) => root.id,
            None => self.make_folder(ROOT_NAME, None, ROOT_MARK)?,
        };
        self.make_folder("UserDictionary", Some(&root), FOLDER_MARK)
    }

    fn make_folder(
        &mut self,
        name: &str,
        parent: Option<&str>,
        mark: &str,
    ) -> Result<String, Failure> {
        let mut metadata = json!({
            "name": name,
            "mimeType": FOLDER_TYPE,
            "properties": { PROPERTY: mark },
        });
        if let Some(parent) = parent {
            metadata["parents"] = json!([parent]);
        }
        let response = self.perform(
            "POST",
            &format!("{API}/files?fields=id"),
            vec![("Content-Type", JSON_TYPE.to_string())],
            metadata.to_string().as_bytes(),
        )?;
        Ok(parse::<Item>(&response.body)?.id)
    }

    /// 大きな辞書も送れるように、送り先を受け取ってから中身を送る。送り終えるまで、前の内容が残る。
    fn upload(
        &mut self,
        method: &str,
        base: &str,
        metadata: &serde_json::Value,
        data: &[u8],
    ) -> Result<Item, Failure> {
        let url = format!(
            "{base}?{}",
            query(&[("uploadType", "resumable"), ("fields", "id,trashed")])
        );
        let headers = vec![
            ("Content-Type", JSON_TYPE.to_string()),
            ("X-Upload-Content-Type", "application/json".to_string()),
            ("X-Upload-Content-Length", data.len().to_string()),
        ];
        let response = self.perform(method, &url, headers, metadata.to_string().as_bytes())?;
        let location = response
            .location
            .filter(|location| {
                http::split(location).is_some_and(|(host, _)| host.ends_with(".googleapis.com"))
            })
            .ok_or(Failure::InvalidResponse)?;
        let response = self.perform(
            "PUT",
            &location,
            vec![("Content-Type", "application/json".to_string())],
            data,
        )?;
        parse(&response.body)
    }

    /// 401 は 1 回だけ更新してやり直す。
    fn perform(
        &mut self,
        method: &str,
        url: &str,
        headers: Vec<(&str, String)>,
        body: &[u8],
    ) -> Result<Response, Failure> {
        for retried in [false, true] {
            let mut request = Request {
                method,
                url,
                headers: headers.clone(),
                body,
            };
            request
                .headers
                .push(("Authorization", format!("Bearer {}", self.access_token()?)));
            let response = self
                .transport
                .send(&request)
                .map_err(|_| Failure::Unavailable)?;
            match response.status {
                200..=299 => return Ok(response),
                401 if !retried => self.access = None,
                401 => break,
                403 => return Err(forbidden(&response.body)),
                429 | 500.. => return Err(Failure::Unavailable),
                status => return Err(Failure::Status(status)),
            }
        }
        Err(Failure::SignInRequired)
    }

    fn access_token(&mut self) -> Result<String, Failure> {
        if let Some((token, expiry)) = &self.access {
            if *expiry > Instant::now() {
                return Ok(token.clone());
            }
        }
        let token = auth::request_token(
            self.transport.as_ref(),
            &self.secret,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", &self.refresh_token),
            ],
        )?;
        let lifetime = Duration::from_secs(token.expires_in.saturating_sub(60).min(24 * 60 * 60));
        self.access = Some((token.access_token.clone(), Instant::now() + lifetime));
        Ok(token.access_token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakeDrive, Scripted};

    fn drive(transport: Arc<dyn Transport>) -> Drive {
        Drive::new(transport, "secret", "refresh")
    }

    #[test]
    fn a_revoked_permission_asks_to_sign_in_again() {
        let server = Arc::new(Scripted::new(400, r#"{"error":"invalid_grant"}"#));
        assert_eq!(drive(server).files().err(), Some(Failure::SignInRequired));
    }

    #[test]
    fn an_expired_access_token_is_renewed_once() {
        let server = Arc::new(FakeDrive::default());
        server.reject_access(1);
        assert!(drive(server.clone()).files().unwrap().is_empty());
        assert_eq!(server.token_requests(), 2);
        server.reject_access(2);
        assert_eq!(drive(server).files().err(), Some(Failure::SignInRequired));
    }

    #[test]
    fn every_page_is_listed() {
        let server = Arc::new(FakeDrive::default());
        server.page_size(1);
        server.put("a.json", b"1");
        server.put("b.json", b"2");
        server.put("c.json", b"3");
        assert_eq!(drive(server).files().unwrap().len(), 3);
    }

    #[test]
    fn a_trashed_or_removed_file_is_made_again() {
        let server = Arc::new(FakeDrive::default());
        let mut drive = drive(server.clone());
        let first = drive.publish("a.json", b"1", None).unwrap();
        assert_eq!(drive.publish("a.json", b"2", Some(&first)).unwrap(), first);
        server.trash(&first);
        let second = drive.publish("a.json", b"3", Some(&first)).unwrap();
        assert_ne!(second, first);
        server.remove(&second);
        let third = drive.publish("a.json", b"4", Some(&second)).unwrap();
        assert_ne!(third, second);
        assert_eq!(drive.read(&third).unwrap().as_deref(), Some(&b"4"[..]));
        assert_eq!(drive.read(&second).unwrap(), None);
        assert_eq!(server.folders(), 2);
    }

    #[test]
    fn the_folder_made_by_an_older_version_is_renamed() {
        let server = Arc::new(FakeDrive::default());
        let mut drive = drive(server.clone());
        let id = drive.publish("a.json", b"1", None).unwrap();
        let (root, name) = server.root();
        assert_eq!(name, ROOT_NAME);

        server.rename(&root, OLD_ROOT_NAME);
        assert_eq!(drive.publish("a.json", b"2", Some(&id)).unwrap(), id);
        assert_eq!(server.root(), (root.clone(), ROOT_NAME.to_string()));

        server.rename(&root, OLD_ROOT_NAME);
        server.fail_renames(true);
        assert_eq!(drive.publish("a.json", b"3", Some(&id)).unwrap(), id);
        assert_eq!(drive.read(&id).unwrap().as_deref(), Some(&b"3"[..]));
        server.fail_renames(false);

        server.rename(&root, "辞書");
        drive.publish("a.json", b"4", Some(&id)).unwrap();
        assert_eq!(server.root(), (root, "辞書".to_string()));
        assert_eq!(server.folders(), 2);
    }

    #[test]
    fn a_renamed_file_gets_its_name_back() {
        let server = Arc::new(FakeDrive::default());
        let mut drive = drive(server.clone());
        let id = drive.publish("a.json", b"1", None).unwrap();
        server.rename(&id, "memo.json");
        assert_eq!(drive.publish("a.json", b"2", Some(&id)).unwrap(), id);
        assert_eq!(server.files(), [(id, "a.json".to_string(), b"2".to_vec())]);
        assert!(!parse::<Item>(br#"{"id":"x"}"#).unwrap().trashed);
    }

    #[test]
    fn the_upload_location_is_restricted_to_google() {
        for location in [
            "http://www.googleapis.com/upload/x",
            "https://example.com/upload/x",
            "https://evilgoogleapis.com/upload/x",
            "https://www.googleapis.com.example.com/upload/x",
        ] {
            let server = Arc::new(FakeDrive::default());
            server.location(location);
            assert_eq!(
                drive(server.clone()).publish("a.json", b"words", None),
                Err(Failure::InvalidResponse),
                "{location}"
            );
            assert!(server.sent_nothing_to("PUT"));
        }
    }

    #[test]
    fn refusals_are_told_apart() {
        assert_eq!(
            forbidden(br#"{"error":{"errors":[{"reason":"storageQuotaExceeded"}]}}"#),
            Failure::StorageFull
        );
        assert_eq!(
            forbidden(br#"{"error":{"errors":[{"reason":"insufficientPermissions"}]}}"#),
            Failure::SignInRequired
        );
        assert_eq!(forbidden(b"rate"), Failure::Unavailable);
    }
}
