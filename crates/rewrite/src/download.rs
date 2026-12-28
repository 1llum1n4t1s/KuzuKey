//! モデルの取得。`.part` に続きから取り、全体の SHA-256 を照合してから置き換えて、検証済みの印を書く。

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::http;
use crate::model::{self, Spec};

/// 受信が進まないまま通信の失敗が続いたとき、続きから取り直す回数。
const RETRIES: u32 = 3;
/// 取得する分に加えて、空けておく容量。
const SPARE: u64 = 256 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchError {
    Cancelled,
    Network,
    DiskFull,
    /// 取得したファイルが違う（自動ではやり直さない）。
    Corrupt,
    Storage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// この長さの続きを要求する（まだ何も受け取っていない）
    Resuming(u64),
    /// 受け取って、この長さになった
    Downloading(u64),
    Verifying,
}

fn storage(error: io::Error) -> FetchError {
    // ERROR_HANDLE_DISK_FULL, ERROR_DISK_FULL
    if matches!(error.raw_os_error(), Some(39 | 112)) {
        FetchError::DiskFull
    } else {
        FetchError::Storage
    }
}

fn free_space(directory: &Path) -> io::Result<u64> {
    let path: Vec<u16> = directory.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut available = 0u64;
    // SAFETY: パスは NUL 終端で、書き込み先は呼び出しの間だけ使う 8 バイト。
    let result = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(available)
    }
}

/// `spec` の検証済みのファイルを `directory` に用意する。
pub fn fetch(
    spec: &Spec,
    directory: &Path,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
) -> Result<(), FetchError> {
    if model::is_trusted(spec, directory) {
        return Ok(());
    }
    std::fs::create_dir_all(directory).map_err(storage)?;
    let path = directory.join(spec.file_name);
    if path.exists() {
        // 印が無い・合わないファイルは、ハッシュを取り直す
        progress(Progress::Verifying);
        let mut file = File::open(&path).map_err(storage)?;
        let matched = model::matches(spec, &mut file, cancelled).map_err(storage)?;
        drop(file);
        return match matched {
            None => Err(FetchError::Cancelled),
            Some(true) => model::trust(spec, directory).map_err(storage),
            Some(false) => {
                std::fs::remove_file(&path).map_err(storage)?;
                Err(FetchError::Corrupt)
            }
        };
    }

    let part = directory.join(format!("{}.part", spec.file_name));
    // 共有しないで開くので、ほかに書いているものがあれば失敗する
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(&part)
        .map_err(storage)?;
    let mut received = file.metadata().map_err(storage)?.len();
    if received > spec.size {
        file.set_len(0).map_err(storage)?;
        received = 0;
    }
    if received < spec.size {
        if free_space(directory).map_err(storage)? < spec.size - received + SPARE {
            return Err(FetchError::DiskFull);
        }
        let mut failures = 0;
        // これまでに受け取れた長さ。これより先へ進んだら、失敗を数え直す
        let mut furthest = received;
        // 続けて、長さの無い 200 だったために続きを残した回数
        let mut kept = 0;
        loop {
            let mut part_kept = false;
            let result = receive(spec, &mut file, &mut part_kept, cancelled, progress);
            kept = if part_kept { kept + 1 } else { 0 };
            match result {
                Ok(()) => break,
                Err(FetchError::Network) => {
                    let length = file.metadata().map_err(storage)?.len();
                    if length > furthest {
                        furthest = length;
                        failures = 0;
                    }
                    if failures >= RETRIES {
                        // どの回も長さが無い配信元では続きを足せないので、次の取得は最初から
                        if kept > RETRIES {
                            file.set_len(0).map_err(storage)?;
                        }
                        return Err(FetchError::Network);
                    }
                    wait(spec.retry_wait * (1 << failures), cancelled)?;
                    failures += 1;
                }
                Err(FetchError::Corrupt) => {
                    drop(file);
                    let _ = std::fs::remove_file(&part);
                    return Err(FetchError::Corrupt);
                }
                Err(error) => return Err(error),
            }
        }
    }
    file.sync_all().map_err(storage)?;
    progress(Progress::Verifying);
    let matched = model::matches(spec, &mut file, cancelled).map_err(storage)?;
    drop(file);
    match matched {
        None => Err(FetchError::Cancelled),
        Some(false) => {
            std::fs::remove_file(&part).map_err(storage)?;
            Err(FetchError::Corrupt)
        }
        Some(true) => {
            std::fs::rename(&part, &path).map_err(storage)?;
            model::trust(spec, directory).map_err(storage)
        }
    }
}

/// 取り消されないか確かめながら `duration` 待つ。
fn wait(duration: Duration, cancelled: &dyn Fn() -> bool) -> Result<(), FetchError> {
    let until = Instant::now() + duration;
    loop {
        if cancelled() {
            return Err(FetchError::Cancelled);
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(Duration::from_millis(100)));
    }
}

/// `file` の続きを 1 回の要求で受け取る。`spec.size` まで受け取れたら成功。
/// 続きを残すために長さの無い 200 を受け取らなかったら、`part_kept` を立てる。
fn receive(
    spec: &Spec,
    file: &mut File,
    part_kept: &mut bool,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
) -> Result<(), FetchError> {
    let mut received = file.seek(SeekFrom::End(0)).map_err(storage)?;
    if cancelled() {
        return Err(FetchError::Cancelled);
    }
    progress(Progress::Resuming(received));
    let mut response = http::get(spec.url, received).map_err(|_| FetchError::Network)?;
    let resumed = response.status == 206
        && response
            .content_range
            .as_deref()
            .is_some_and(|range| range.starts_with(&format!("bytes {received}-")));
    if !resumed {
        if response.status == 416 {
            file.set_len(0).map_err(storage)?;
        }
        // 取得するものより短いと書かれた 200 は別の内容（公衆無線の認証画面など）なので、続きを残す
        if response.status != 200
            || response
                .content_length
                .is_some_and(|length| length < spec.size)
        {
            return Err(FetchError::Network);
        }
        // 長さの無い 200 は中身を確かめられないので、続きがあれば触らない
        if received > 0 && response.content_length.is_none() {
            *part_kept = true;
            return Err(FetchError::Network);
        }
        // Range が使われなかったので、最初から
        file.set_len(0).map_err(storage)?;
        file.rewind().map_err(storage)?;
        received = 0;
    }
    let result = read_body(spec, file, &mut response, received, cancelled, progress);
    // 長さの無い 200 が途中で終わったら、別の内容かもしれないので、続きにしない
    if result.is_err() && !resumed && response.content_length.is_none() {
        file.set_len(0).map_err(storage)?;
    }
    result
}

/// 応答の本文を、`received` の位置から `file` に書く。
fn read_body(
    spec: &Spec,
    file: &mut File,
    response: &mut http::Response,
    mut received: u64,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(Progress),
) -> Result<(), FetchError> {
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        if cancelled() {
            return Err(FetchError::Cancelled);
        }
        let read = response
            .read(&mut buffer)
            .map_err(|_| FetchError::Network)?;
        if read == 0 {
            break;
        }
        received += read as u64;
        if received > spec.size {
            return Err(FetchError::Corrupt);
        }
        file.write_all(&buffer[..read]).map_err(storage)?;
        progress(Progress::Downloading(received));
    }
    if received == spec.size {
        return Ok(());
    }
    Err(FetchError::Network)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::path::PathBuf;

    const BODY: &[u8] = b"0123456789abcdefghij";

    fn sha256(bytes: &[u8]) -> &'static str {
        use sha2::{Digest, Sha256};
        let hex: String = Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        hex.leak()
    }

    /// 要求ごとに、`responses` を順に返す。受けた `Range` を記録して返す。
    fn serve(responses: Vec<Vec<u8>>) -> (Spec, std::thread::JoinHandle<Vec<Option<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/model", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            responses
                .into_iter()
                .map(|response| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut range = None;
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        if let Some(value) = line.strip_prefix("Range: ") {
                            range = Some(value.trim().to_string());
                        }
                        if line.trim().is_empty() {
                            break;
                        }
                    }
                    // 取得する側が先に閉じることがある
                    let _ = stream.write_all(&response);
                    range
                })
                .collect()
        });
        let spec = Spec {
            url: url.leak(),
            file_name: "model.bin",
            size: BODY.len() as u64,
            sha256: sha256(BODY),
            retry_wait: Duration::from_millis(1),
        };
        (spec, thread)
    }

    fn response(status: &str, headers: &str, length: usize, body: &[u8]) -> Vec<u8> {
        let mut bytes = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n{headers}\r\n"
        )
        .into_bytes();
        bytes.extend_from_slice(body);
        bytes
    }

    fn ok(body: &[u8]) -> Vec<u8> {
        response("200 OK", "", body.len(), body)
    }

    fn directory(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("kuzukey-rewrite-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn run(spec: &Spec, directory: &Path) -> Result<(), FetchError> {
        fetch(spec, directory, &|| false, &|_| {})
    }

    #[test]
    fn downloads_verifies_and_is_not_fetched_again() {
        let directory = directory("fresh");
        let (spec, server) = serve(vec![ok(BODY)]);
        assert_eq!(run(&spec, &directory), Ok(()));
        assert_eq!(server.join().unwrap(), [None]);
        assert!(model::is_trusted(&spec, &directory));
        assert!(!directory.join("model.bin.part").exists());
        // 2 回目は要求しない（サーバーはもう待っていない）
        assert_eq!(run(&spec, &directory), Ok(()));
        // 印が無ければハッシュを取り直し、合えば要求せずに印を書く
        model::distrust(&spec, &directory);
        assert_eq!(run(&spec, &directory), Ok(()));
        assert!(model::is_trusted(&spec, &directory));
        // 中身が変わっていれば消して失敗にする
        std::fs::write(directory.join("model.bin"), [b'x'; 20]).unwrap();
        model::distrust(&spec, &directory);
        assert_eq!(run(&spec, &directory), Err(FetchError::Corrupt));
        assert!(!directory.join("model.bin").exists());
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn keeps_retrying_while_the_download_advances() {
        let directory = directory("advance");
        // 2 バイトずつ進んでは切れる（やり直しの回数より多い）
        let mut responses = vec![response("200 OK", "", BODY.len(), &BODY[..2])];
        for start in (2..BODY.len()).step_by(2) {
            responses.push(response(
                "206 Partial Content",
                &format!("Content-Range: bytes {start}-19/20\r\n"),
                BODY.len() - start,
                &BODY[start..start + 2],
            ));
        }
        let (spec, server) = serve(responses);
        assert_eq!(run(&spec, &directory), Ok(()));
        let ranges: Vec<_> = std::iter::once(None)
            .chain(
                (2..BODY.len())
                    .step_by(2)
                    .map(|start| Some(format!("bytes={start}-"))),
            )
            .collect();
        assert_eq!(server.join().unwrap(), ranges);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn starts_over_when_range_is_ignored() {
        let directory = directory("restart");
        std::fs::write(directory.join("model.bin.part"), b"zzzz").unwrap();
        let (spec, server) = serve(vec![ok(BODY)]);
        assert_eq!(run(&spec, &directory), Ok(()));
        assert_eq!(server.join().unwrap(), [Some("bytes=4-".to_string())]);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    /// 認証前の公衆無線などが返す、短い別の内容の 200。
    const PORTAL: &[u8] = b"<html>";

    #[test]
    fn a_short_200_keeps_the_part() {
        let directory = directory("portal-part");
        std::fs::write(directory.join("model.bin.part"), &BODY[..5]).unwrap();
        let (spec, server) = serve(vec![ok(PORTAL); 4]);
        assert_eq!(run(&spec, &directory), Err(FetchError::Network));
        assert_eq!(server.join().unwrap().len(), 4);
        assert_eq!(
            std::fs::read(directory.join("model.bin.part")).unwrap(),
            &BODY[..5]
        );
        std::fs::remove_dir_all(&directory).unwrap();
    }

    /// `Content-Length` を書かずに、閉じて終わる 200。
    fn no_length(body: &[u8]) -> Vec<u8> {
        [b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n", body].concat()
    }

    #[test]
    fn a_200_without_length_keeps_the_part() {
        let directory = directory("unsized-part");
        std::fs::write(directory.join("model.bin.part"), &BODY[..5]).unwrap();
        let rest = response(
            "206 Partial Content",
            "Content-Range: bytes 5-19/20\r\n",
            15,
            &BODY[5..],
        );
        let (spec, server) = serve(vec![no_length(PORTAL), rest]);
        assert_eq!(run(&spec, &directory), Ok(()));
        let range = Some("bytes=5-".to_string());
        assert_eq!(server.join().unwrap(), [range.clone(), range]);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn starts_over_when_every_response_has_no_length() {
        let directory = directory("unsized-always");
        let part = directory.join("model.bin.part");
        std::fs::write(&part, &BODY[..5]).unwrap();
        let (spec, server) = serve(vec![no_length(BODY); 4]);
        assert_eq!(run(&spec, &directory), Err(FetchError::Network));
        assert_eq!(server.join().unwrap().len(), 4);
        // 次の取得は、最初から受け取れる
        let (spec, server) = serve(vec![no_length(BODY)]);
        assert_eq!(run(&spec, &directory), Ok(()));
        assert_eq!(server.join().unwrap(), [None]);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_broken_200_without_length_is_not_resumed_from() {
        let directory = directory("unsized-broken");
        let body = vec![b'a'; 100_000];
        // 読み取り 1 回分を渡した後、次の区切りが壊れていて、本文の途中で読み取りが失敗する
        let broken = [
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n10000\r\n"
                [..],
            &[b'x'; 0x10000],
            b"\r\nzz\r\n",
        ]
        .concat();
        let (mut spec, server) = serve(vec![broken, ok(&body)]);
        spec.size = body.len() as u64;
        spec.sha256 = sha256(&body);
        assert_eq!(run(&spec, &directory), Ok(()));
        assert_eq!(server.join().unwrap(), [None, None]);
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_short_200_is_not_resumed_from() {
        // 長さのある応答と、長さを書かずに閉じる応答
        for (name, first) in [("sized", ok(PORTAL)), ("unsized", no_length(PORTAL))] {
            let directory = directory(name);
            let (spec, server) = serve(vec![first, ok(BODY)]);
            assert_eq!(run(&spec, &directory), Ok(()), "{name}");
            assert_eq!(server.join().unwrap(), [None, None], "{name}");
            std::fs::remove_dir_all(&directory).unwrap();
        }
    }

    #[test]
    fn rejects_wrong_files() {
        for (name, body) in [("long", [BODY, b"!"].concat()), ("hash", vec![b'x'; 20])] {
            let directory = directory(name);
            let (spec, server) = serve(vec![ok(&body)]);
            assert_eq!(run(&spec, &directory), Err(FetchError::Corrupt), "{name}");
            server.join().unwrap();
            assert!(!directory.join("model.bin.part").exists(), "{name}");
            assert!(!directory.join("model.bin").exists(), "{name}");
            std::fs::remove_dir_all(&directory).unwrap();
        }
    }

    #[test]
    fn gives_up_after_the_retries_and_keeps_the_part() {
        let directory = directory("network");
        let failure = response("500 Error", "", 0, b"");
        let (spec, server) = serve(vec![failure; 4]);
        std::fs::write(directory.join("model.bin.part"), &BODY[..5]).unwrap();
        assert_eq!(run(&spec, &directory), Err(FetchError::Network));
        assert_eq!(server.join().unwrap().len(), 4);
        assert_eq!(
            std::fs::read(directory.join("model.bin.part")).unwrap(),
            &BODY[..5]
        );
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn cancel_keeps_the_part_for_the_next_time() {
        let directory = directory("cancel");
        let (spec, server) = serve(vec![ok(BODY)]);
        let cancel = Cell::new(false);
        let result = fetch(&spec, &directory, &|| cancel.get(), &|progress| {
            if let Progress::Downloading(1..) = progress {
                cancel.set(true);
            }
        });
        assert_eq!(result, Err(FetchError::Cancelled));
        server.join().unwrap();
        assert!(directory.join("model.bin.part").exists());
        assert!(!directory.join("model.bin").exists());
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
