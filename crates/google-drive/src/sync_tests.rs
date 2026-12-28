use std::path::Path;
use std::sync::Arc;

use shared::user_dictionary::UserWord;

use super::*;
use crate::fake::FakeDrive;

/// 1 台の PC。
struct Pc {
    directory: tempfile::TempDir,
    paths: Paths,
    memory: Memory,
    drive: Drive,
    connection: &'static str,
    now: u64,
}

fn word(reading: &str, text: &str, comment: &str) -> UserWord {
    UserWord {
        reading: reading.into(),
        word: text.into(),
        pos: "noun".into(),
        comment: comment.into(),
    }
}

impl Pc {
    fn new(server: &Arc<FakeDrive>) -> Pc {
        let directory = tempfile::tempdir().unwrap();
        let paths = Paths {
            data_dir: directory.path().join("data"),
            local_dir: directory.path().join("local"),
        };
        Pc {
            directory,
            paths,
            memory: Memory::default(),
            drive: Drive::new(server.clone(), "secret", "refresh"),
            connection: "one",
            now: 1000,
        }
    }

    fn with_device(server: &Arc<FakeDrive>, device: &str) -> Pc {
        let pc = Pc::new(server);
        std::fs::create_dir_all(&pc.paths.local_dir).unwrap();
        std::fs::write(pc.paths.device_id(), device).unwrap();
        pc
    }

    fn sync_while(&mut self, connected: &dyn Fn() -> bool) -> Outcome {
        self.now += 100;
        Cycle {
            paths: &self.paths,
            connection: self.connection,
            connected,
            now: self.now,
            computer: "TEST-PC",
            app_version: "1.1.2",
        }
        .run(&mut self.drive, &mut self.memory)
    }

    fn sync(&mut self) -> Outcome {
        self.sync_while(&|| true)
    }

    fn ok(&mut self) -> Outcome {
        let outcome = self.sync();
        assert_eq!((outcome.error, outcome.busy), (None, false));
        outcome
    }

    fn edit(&mut self, remove: Option<&UserWord>, add: Option<&UserWord>) {
        self.now += 100;
        store::edit(&self.paths, self.now, remove, add).unwrap();
    }

    fn add(&mut self, reading: &str, text: &str) {
        self.edit(None, Some(&word(reading, text, "")));
    }

    fn words(&self) -> Vec<(String, String)> {
        let mut words: Vec<_> = store::read_dictionary(&self.paths)
            .unwrap()
            .entries
            .into_iter()
            .map(|entry| (entry.word, entry.comment))
            .collect();
        words.sort();
        words
    }

    fn names(&self) -> Vec<String> {
        folder::list(&folder::sync_dir(&mirror_dir(&self.paths)))
            .unwrap()
            .into_iter()
            .map(|file| file.name)
            .collect()
    }

    fn device(&self) -> String {
        std::fs::read_to_string(self.paths.device_id()).unwrap()
    }

    fn exists(&self, path: &str) -> bool {
        self.directory
            .path()
            .join("local")
            .join(Path::new(path))
            .exists()
    }
}

fn pairs(words: &[(&str, &str)]) -> Vec<(String, String)> {
    words
        .iter()
        .map(|(word, comment)| (word.to_string(), comment.to_string()))
        .collect()
}

#[test]
fn two_pcs_exchange_additions_changes_and_removals() {
    let server = Arc::new(FakeDrive::default());
    let (mut one, mut two) = (Pc::new(&server), Pc::new(&server));
    one.add("あ", "亜");
    one.ok();
    two.add("い", "伊");
    two.ok();
    one.ok();
    assert_eq!(one.words(), pairs(&[("亜", ""), ("伊", "")]));
    assert_eq!(two.words(), one.words());

    two.edit(Some(&word("あ", "亜", "")), Some(&word("あ", "亜", "メモ")));
    two.ok();
    assert!(one.ok().dictionary_changed);
    assert_eq!(one.words(), pairs(&[("亜", "メモ"), ("伊", "")]));

    one.edit(Some(&word("い", "伊", "")), None);
    one.ok();
    two.ok();
    assert_eq!(two.words(), pairs(&[("亜", "メモ")]));
    assert_eq!(server.files().len(), 2);
    assert_eq!(two.ok().devices, 2);

    // 変化がない回は、一覧の 1 回だけ
    one.ok();
    server.take_requests();
    assert!(one.ok().unchanged);
    assert_eq!(server.take_requests().len(), 1);
}

#[test]
fn a_failed_upload_is_sent_again_and_never_overwritten_by_receiving() {
    let server = Arc::new(FakeDrive::default());
    let mut one = Pc::new(&server);
    one.add("あ", "亜");
    one.ok();
    one.add("い", "伊");
    server.fail_uploads(Some(503));
    let outcome = one.sync();
    assert_eq!(outcome.error, Some(ErrorKind::DriveUnavailable));
    // 写しには新しい内容があり、次の受け取りで前の内容に戻さない
    let own = folder::sync_dir(&mirror_dir(&one.paths)).join(format!("{}.json", one.device()));
    let unsent = std::fs::read(&own).unwrap();
    assert_eq!(one.sync().error, Some(ErrorKind::DriveUnavailable));
    assert_eq!(std::fs::read(&own).unwrap(), unsent);
    server.fail_uploads(None);
    let device = one.device();
    one.ok();
    assert_eq!(server.files()[0].2, unsent);
    assert_eq!(one.device(), device);

    server.offline(true);
    assert_eq!(one.sync().error, Some(ErrorKind::DriveUnavailable));
}

#[test]
fn a_lost_index_entry_after_sending_is_not_a_collision() {
    let server = Arc::new(FakeDrive::default());
    let mut one = Pc::new(&server);
    one.add("あ", "亜");
    one.ok();
    let before = std::fs::read(index_path(&one.paths)).unwrap();
    one.add("い", "伊");
    one.ok();
    // 送った直後に、索引の保存の前に止まった
    std::fs::write(index_path(&one.paths), before).unwrap();
    let device = one.device();
    one.ok();
    assert_eq!(one.device(), device);
    assert_eq!(server.files().len(), 1);
}

#[test]
fn another_pc_with_the_same_device_id_makes_a_new_one() {
    const DEVICE: &str = "0123456789abcdef0123456789abcdef";
    let server = Arc::new(FakeDrive::default());
    let mut one = Pc::with_device(&server, DEVICE);
    let mut two = Pc::with_device(&server, DEVICE);
    one.add("あ", "亜");
    one.ok();
    two.add("い", "伊");
    two.ok();
    one.ok();
    assert_ne!(one.device(), DEVICE);
    assert_eq!(one.words(), pairs(&[("亜", ""), ("伊", "")]));
    two.ok();
    assert_eq!(two.device(), DEVICE);
    assert_eq!(two.words(), one.words());
    assert_eq!(server.files().len(), 2);
}

#[test]
fn an_unreadable_file_stops_the_first_join_only() {
    let server = Arc::new(FakeDrive::default());
    let (mut one, mut two) = (Pc::new(&server), Pc::new(&server));
    one.add("あ", "亜");
    one.ok();
    let id = server.files()[0].0.clone();
    two.add("い", "伊");
    server.unreadable(&id, true);
    assert_eq!(two.sync().error, Some(ErrorKind::DriveUnavailable));
    assert!(!two.paths.sync_record().exists());
    assert_eq!(server.files().len(), 1);
    server.unreadable(&id, false);
    two.ok();

    // 始めた後は、読めたものだけで続ける
    one.add("う", "宇");
    one.ok();
    let id = server.files().last().unwrap().0.clone();
    server.unreadable(&id, true);
    two.add("え", "江");
    assert_eq!(two.sync().error, Some(ErrorKind::DriveUnavailable));
    assert_eq!(server.files().len(), 2);
    server.unreadable(&id, false);
    two.ok();
    assert_eq!(two.words().len(), 4);
}

#[test]
fn trashed_and_removed_files_are_followed() {
    let server = Arc::new(FakeDrive::default());
    let (mut one, mut two) = (Pc::new(&server), Pc::new(&server));
    one.add("あ", "亜");
    one.ok();
    two.ok();
    assert_eq!(two.names().len(), 2);
    let first = server.files()[0].0.clone();
    // 消えた端末のファイルは写しからも消す。取り込んだ語は残る
    server.remove(&first);
    two.ok();
    assert_eq!(two.names(), [format!("{}.json", two.device())]);
    assert_eq!(two.words(), pairs(&[("亜", "")]));
    // 自分のファイルは作り直す
    one.ok();
    let again = server
        .files()
        .into_iter()
        .find(|file| file.1.starts_with(&one.device()))
        .unwrap()
        .0;
    server.trash(&again);
    one.ok();
    assert_eq!(
        server
            .files()
            .iter()
            .filter(|file| file.1.starts_with(&one.device()))
            .count(),
        1
    );
}

#[test]
fn files_with_the_same_or_dangerous_names() {
    let server = Arc::new(FakeDrive::default());
    server.put("same.json", b"old");
    let newer = server.put("SAME.json", b"new");
    for name in [
        r"..\evil.json",
        "a/b.json",
        "c:evil.json",
        "CON.json",
        "com1.json",
        "lpt9 .x.json",
        ".hidden.json",
        "~temporary.json",
        "memo.txt",
        &format!("{}.json", "長".repeat(200)),
    ] {
        server.put(name, b"{}");
    }
    let mut one = Pc::new(&server);
    one.ok();
    let names = one.names();
    assert!(
        names.contains(&"SAME.json".to_string()),
        "{newer} {names:?}"
    );
    assert!(names.iter().any(|name| name.starts_with("same (id")));
    // 2 つと、自分のファイル
    assert_eq!(names.len(), 3);
    assert!(!one.exists("evil.json"));
    assert!(!one.exists(r"drive\KuzuKey\evil.json"));
    for name in ["conin.json", "com.json", "com10.json", "a b (x).json"] {
        assert!(is_safe_name(name), "{name}");
    }
}

#[test]
fn reconnecting_rebuilds_the_mirror_and_the_index() {
    let server = Arc::new(FakeDrive::default());
    let mut one = Pc::new(&server);
    one.add("あ", "亜");
    one.ok();
    let stray = folder::sync_dir(&mirror_dir(&one.paths)).join("stray.json");
    std::fs::write(&stray, "{}").unwrap();
    // 別のアカウントにつなぐ
    let other = Arc::new(FakeDrive::default());
    one.drive = Drive::new(other.clone(), "secret", "refresh");
    one.connection = "two";
    let device = one.device();
    one.ok();
    assert!(!stray.exists());
    assert_eq!(other.files().len(), 1);
    assert_eq!(one.device(), device);
    assert_eq!(one.words(), pairs(&[("亜", "")]));
}

#[test]
fn an_unreadable_own_file_after_reconnecting_keeps_the_device_id() {
    let server = Arc::new(FakeDrive::default());
    let mut one = Pc::new(&server);
    one.add("あ", "亜");
    one.ok();
    let id = server.files()[0].0.clone();
    let device = one.device();
    one.connection = "two";
    server.unreadable(&id, true);
    assert_eq!(one.sync().error, Some(ErrorKind::DriveUnavailable));
    server.unreadable(&id, false);
    one.ok();
    assert_eq!(one.device(), device);
    assert_eq!(server.files().len(), 1);
}

#[test]
fn nothing_is_written_after_the_connection_changes() {
    let server = Arc::new(FakeDrive::default());
    let mut one = Pc::new(&server);
    one.add("あ", "亜");
    assert!(one.sync_while(&|| false).busy);
    assert!(!one.exists("drive_index.json"));
    assert!(server.files().is_empty());
    // 写しに書いた後、送る直前に変わった
    let mirror = folder::sync_dir(&mirror_dir(&one.paths));
    let written = || folder::list(&mirror).is_ok_and(|files| !files.is_empty());
    let outcome = one.sync_while(&|| !written());
    assert!(outcome.busy);
    assert!(written());
    assert!(server.files().is_empty());
}

#[test]
fn an_unsent_copy_survives_the_own_file_leaving_the_list_and_coming_back() {
    let server = Arc::new(FakeDrive::default());
    let mut one = Pc::new(&server);
    one.add("あ", "亜");
    one.ok();
    let id = server.files()[0].0.clone();
    one.add("い", "伊");
    server.fail_uploads(Some(503));
    assert_eq!(one.sync().error, Some(ErrorKind::DriveUnavailable));
    let own = folder::sync_dir(&mirror_dir(&one.paths)).join(format!("{}.json", one.device()));
    let unsent = std::fs::read(&own).unwrap();
    server.trash(&id);
    assert_eq!(one.sync().error, Some(ErrorKind::DriveUnavailable));
    server.restore(&id);
    assert_eq!(one.sync().error, Some(ErrorKind::DriveUnavailable));
    assert_eq!(std::fs::read(&own).unwrap(), unsent);
    server.fail_uploads(None);
    one.ok();
    assert_eq!(server.files().len(), 1);
    assert_eq!(server.files()[0].2, unsent);
}

#[test]
fn an_oversized_file_is_skipped_and_the_own_one_is_sent_again() {
    let big = vec![b' '; MAX_FILE_BYTES as usize + 1];
    let server = Arc::new(FakeDrive::default());
    let (mut one, mut two) = (Pc::new(&server), Pc::new(&server));
    server.put("big.json", &big);
    // 待っても直らないので、同期の記録が無い回も止めない
    one.add("あ", "亜");
    one.ok();
    two.ok();
    let name = format!("{}.json", one.device());
    let id = server
        .files()
        .into_iter()
        .find(|file| file.1 == name)
        .unwrap()
        .0;
    server.replace(&id, big.clone());
    // 写しの前の内容は残す
    let mirrored = folder::sync_dir(&mirror_dir(&two.paths)).join(&name);
    let before = std::fs::read(&mirrored).unwrap();
    two.ok();
    assert_eq!(std::fs::read(&mirrored).unwrap(), before);
    // 自分のファイルなら、同じファイルに送り直す（索引を忘れた後も）
    let size = || {
        let files = server.files();
        let own = files.iter().find(|file| file.0 == id).unwrap();
        (files.len(), own.2.len())
    };
    one.ok();
    assert!(size().1 < big.len());
    server.replace(&id, big.clone());
    one.connection = "two";
    one.ok();
    assert_eq!(size().0, 3);
    assert!(size().1 < big.len());
}

#[test]
fn a_failure_is_logged_once_until_it_changes() {
    let mut logged = Vec::new();
    assert!(first_time(&mut logged, Failure::Status(503)));
    assert!(!first_time(&mut logged, Failure::Status(503)));
    assert!(first_time(&mut logged, Failure::Status(400)));
    logged.clear();
    assert!(first_time(&mut logged, Failure::Status(503)));
}

#[test]
fn stopping_removes_the_local_files_and_keeps_the_drive() {
    let server = Arc::new(FakeDrive::default());
    let mut one = Pc::new(&server);
    one.add("あ", "亜");
    one.ok();
    crate::token::save(&one.paths, "refresh").unwrap();
    server.take_requests();
    forget(&one.paths).unwrap();
    assert!(!one.exists("drive"));
    assert!(!one.exists("drive_index.json"));
    assert!(!one.exists("google_drive.dat"));
    assert_eq!(server.files().len(), 1);
    assert!(server.take_requests().is_empty());
    forget(&one.paths).unwrap();
}

#[test]
fn a_failed_removal_does_not_stop_the_others() {
    let server = Arc::new(FakeDrive::default());
    let mut one = Pc::new(&server);
    one.ok();
    crate::token::save(&one.paths, "refresh").unwrap();
    // 索引の場所がフォルダーだと、ファイルとしては消せない
    let index = index_path(&one.paths);
    std::fs::remove_file(&index).unwrap();
    std::fs::create_dir(&index).unwrap();
    assert!(forget(&one.paths).is_err());
    assert!(!one.exists("drive"));
    assert!(!one.exists("google_drive.dat"));
}

#[test]
fn leftovers_are_removed_only_when_not_connected() {
    let server = Arc::new(FakeDrive::default());
    let mut one = Pc::new(&server);
    one.ok();
    crate::token::save(&one.paths, "refresh").unwrap();
    forget_unused(&one.paths, || None::<()>).unwrap();
    assert!(one.exists("drive"));
    assert!(one.exists("google_drive.dat"));
    forget_unused(&one.paths, || Some(())).unwrap();
    assert!(!one.exists("drive"));
    assert!(!one.exists("drive_index.json"));
    assert!(!one.exists("google_drive.dat"));
}
