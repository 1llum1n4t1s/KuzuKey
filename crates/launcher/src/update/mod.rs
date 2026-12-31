//! 自動アップデートと、設定アプリの「今すぐ更新」。
//!
//! 昇格した更新タスク（`launcher.exe --update`）が動かす。起動（サインイン）の直後と、動いている間は
//! 1 日 1 回、配信元の版を確かめて、新しければインストーラーを取得・検証する。サインインから間もなければ続けて、
//! そうでなければ次の起動（サインイン）で静かに実行する。
//! どの失敗でも panic せず、IME の起動を妨げない。

mod state;
mod system;
mod trust;

use self::state::{Pending, Reason, Stage, State};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use update_feed::feed::{self, Feed};
use update_feed::http;
use update_feed::installed::{self, may_install, needs_repair};
use update_feed::manual::Outcome;
use update_feed::version::Version;

#[cfg(not(feature = "update-test"))]
const _: () = assert!(!update_feed::TEST_BUILD);

const CURRENT: &str = env!("KUZUKEY_VERSION");
/// 前回の確認から、次に確認するまで。
const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
/// 期限が来たかを見る間隔。
const POLL_INTERVAL: Duration = Duration::from_secs(60 * 60);
/// 起動の直後に確かめられなかったとき（まだネットワークにつながっていないなど）に、最初にやり直すまで。
/// やり直すたびに倍にして、`POLL_INTERVAL` まで延ばす。
const STARTUP_RETRY: Duration = Duration::from_secs(60);
/// サインインからこの時間までに取得できた版は、次のサインインを待たずに適用する（使っている最中には入れ替えない）。
const APPLY_AFTER_SIGN_IN: Duration = Duration::from_secs(5 * 60);
const STATE_FILE: &str = "state.json";
/// インストーラーを起動してから、結果が出ていなくても実行中とみなす時間。
const APPLY_GRACE_SECS: u64 = 10 * 60;
/// 同じ版のインストーラーを適用する回数の上限。超えたら版の失敗にする。
const MAX_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Startup {
    Continue,
    /// インストーラーを起動したので、launcher は終了する。
    Exit,
}

/// 取得済みの版があれば適用し、前回の適用の結果を確かめる。起動して最初に呼ぶ。
pub fn startup() -> Startup {
    let Some(current) = Version::parse(CURRENT) else {
        return Startup::Continue;
    };
    let Some(dir) = system::update_dir().filter(|dir| dir.is_dir()) else {
        return Startup::Continue;
    };
    let Some(_lock) = system::lock(&dir) else {
        return Startup::Continue;
    };
    let state_path = dir.join(STATE_FILE);
    let Ok(mut state) = State::load(&state_path) else {
        return Startup::Continue;
    };
    let display = installed::display_version();

    match at_startup(current, display.as_deref(), auto_update(), &state, now()) {
        StartupAction::Nothing => remove_downloads(&dir),
        StartupAction::Keep => {}
        StartupAction::Conclude { installed } => {
            conclude(&mut state, installed);
            remove_downloads(&dir);
            let _ = state.save(&state_path);
        }
        StartupAction::Discard => {
            state.pending = None;
            remove_downloads(&dir);
            let _ = state.save(&state_path);
        }
        StartupAction::Apply(version) => {
            return apply(&dir, &mut state, current, version);
        }
    }
    Startup::Continue
}

/// 適用していた版の結果を記録して、取得の記録を外す。
fn conclude(state: &mut State, installed: bool) {
    if let Some(pending) = state.pending.take() {
        if installed {
            state.record_installed(&pending.version, now());
        } else {
            state.record_failure(
                &pending.version,
                Reason::Install,
                "installer did not finish",
                now(),
            );
        }
    }
}

/// 適用していた版が入ったか。動いている版と、インストーラーが記録した版の両方で確かめる。
fn is_installed(pending: &str, current: Version, display_version: Option<&str>) -> bool {
    let version = Version::parse(pending);
    version == Some(current) && display_version.and_then(Version::numeric_prefix) == version
}

/// インストーラーを起動した直後で、まだ結果が出ていないとみなすか。
fn is_running(pending: &Pending, now: u64) -> bool {
    pending.at <= now && now - pending.at < APPLY_GRACE_SECS
}

fn apply(dir: &Path, state: &mut State, current: Version, version: Version) -> Startup {
    let state_path = dir.join(STATE_FILE);
    let setup = dir.join(feed::setup_file_name(version));
    let Some(pending) = state.pending.clone() else {
        return Startup::Continue;
    };
    let Some((file, hash)) = system::open_protected(&setup).ok().and_then(|mut file| {
        let hash = hash_file(&mut file).ok()?;
        Some((file, hash))
    }) else {
        remove_downloads(dir);
        state.pending = Some(Pending {
            stage: Stage::Ready,
            ..pending
        });
        let _ = state.save(&state_path);
        return Startup::Continue;
    };
    let retry = Pending {
        stage: Stage::Ready,
        at: now(),
        attempts: pending.attempts.saturating_add(1),
        ..pending.clone()
    };

    let verified = if hash == pending.sha256 {
        let repair = needs_repair(current, installed::display_version().as_deref());
        trust::verify(&setup, &file, version, current, repair)
            .map_err(|reason| (reason, "verification failed before install"))
    } else {
        Err((Reason::Signature, "sha256 mismatch before install"))
    };
    if let Err((reason, detail)) = verified {
        drop(file);
        state.pending = None;
        state.record_failure(&pending.version, reason, detail, now());
        remove_downloads(dir);
        let _ = state.save(&state_path);
        return Startup::Continue;
    }

    state.pending = Some(Pending {
        stage: Stage::Applying,
        ..retry.clone()
    });
    if state.save(&state_path).is_err() {
        return Startup::Continue;
    }
    match system::spawn_installer(&setup, dir) {
        Ok(()) => Startup::Exit,
        Err(_) => {
            drop(file);
            state.pending = Some(retry);
            let _ = state.save(&state_path);
            Startup::Continue
        }
    }
}

/// 確認と取得を繰り返す。起動の直後は、前の確認からの間隔を見ずに確かめる。置き場が無い（昇格していない・導入先でない）ときと、
/// インストーラーを起動したときは戻る。
pub fn run() {
    let Some(current) = Version::parse(CURRENT) else {
        return;
    };
    let Some(dir) = system::update_dir() else {
        return;
    };
    let mut retry = STARTUP_RETRY;
    loop {
        match check(&dir, current, true) {
            Checked::Done => break,
            Checked::Exit => return,
            Checked::Retry => {}
        }
        std::thread::sleep(retry);
        retry = (retry * 2).min(POLL_INTERVAL);
    }
    loop {
        std::thread::sleep(POLL_INTERVAL);
        if check(&dir, current, false) == Checked::Exit {
            return;
        }
    }
}

/// 利用者が設定アプリの「今すぐ更新」を押した。本人の操作なので、自動アップデートの設定・確認の間隔・
/// 過去の失敗に関わらず、最新版を取得して確かめ、適用する。検証は自動アップデートと同じ。
pub fn update_now() -> Outcome {
    let Some(current) = Version::parse(CURRENT) else {
        return Outcome::Failed;
    };
    let Some(dir) = system::update_dir().filter(|dir| std::fs::create_dir_all(dir).is_ok()) else {
        return Outcome::Failed;
    };
    let Some(_lock) = system::lock(&dir) else {
        return Outcome::Busy;
    };
    if crate::setup_running() {
        return Outcome::Busy;
    }
    let base = http::base();
    let Ok(Some(feed)) = http::latest(&base) else {
        return Outcome::Network;
    };
    let repair = needs_repair(current, installed::display_version().as_deref());
    if !may_install(feed.version, current, repair) {
        return Outcome::UpToDate;
    }
    let state_path = dir.join(STATE_FILE);
    let Ok(mut state) = State::load(&state_path) else {
        return Outcome::Failed;
    };
    if let Some(pending) = state
        .pending
        .as_ref()
        .filter(|pending| pending.stage == Stage::Applying)
    {
        let display = installed::display_version();
        if is_installed(&pending.version, current, display.as_deref()) {
            conclude(&mut state, true);
        } else if is_running(pending, now()) {
            return Outcome::Busy;
        }
    }
    state.last_checked_at = now();
    state.pending = None;
    remove_downloads(&dir);
    let sha256 = match download(&dir, &base, &feed, current) {
        Ok(sha256) => sha256,
        Err(Some(reason)) => {
            state.record_failure(
                &feed.version.to_string(),
                reason,
                "verification failed after download",
                now(),
            );
            let _ = state.save(&state_path);
            return Outcome::Rejected;
        }
        Err(None) => {
            let _ = state.save(&state_path);
            return Outcome::Network;
        }
    };
    state.pending = Some(Pending {
        version: feed.version.to_string(),
        sha256,
        stage: Stage::Ready,
        at: now(),
        attempts: 0,
    });
    match apply(&dir, &mut state, current, feed.version) {
        Startup::Exit => Outcome::Started,
        Startup::Continue => Outcome::Failed,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Checked {
    /// 確かめた。または、自動アップデートが無効か、まだ確かめなくてよい。
    Done,
    /// 配信元の版を確かめられなかったか、設定か状態を読めなかった。
    Retry,
    /// インストーラーを起動したので、launcher は終了する。
    Exit,
}

/// `first`（起動の直後）のときは、前の確認からの間隔を見ない。
fn check(dir: &Path, current: Version, first: bool) -> Checked {
    match auto_update() {
        Some(true) => {}
        Some(false) => return Checked::Done,
        None => return Checked::Retry,
    }
    if std::fs::create_dir_all(dir).is_err() {
        return Checked::Retry;
    }
    let Some(_lock) = system::lock(dir) else {
        return Checked::Retry;
    };
    let state_path = dir.join(STATE_FILE);
    let Ok(mut state) = State::load(&state_path) else {
        return Checked::Retry;
    };
    if !first && !is_due(state.last_checked_at, now()) {
        return Checked::Done;
    }

    let base = http::base();
    let Ok(Some(feed)) = http::latest(&base) else {
        return Checked::Retry;
    };
    state.last_checked_at = now();

    let downloaded = dir.join(feed::setup_file_name(feed.version)).is_file();
    let display = installed::display_version();
    match after_feed(
        current,
        feed.version,
        display.as_deref(),
        &state,
        downloaded,
    ) {
        FeedAction::Keep => {}
        FeedAction::DropPending => {
            state.pending = None;
            remove_downloads(dir);
        }
        FeedAction::Download => {
            remove_downloads(dir);
            let result = download(dir, &base, &feed, current);
            let downloaded = result.is_ok();
            record_download(&mut state, feed.version, result);
            let display = installed::display_version();
            if downloaded
                && applies_now(system::since_sign_in(), crate::setup_running())
                && at_startup(current, display.as_deref(), auto_update(), &state, now())
                    == StartupAction::Apply(feed.version)
            {
                return match apply(dir, &mut state, current, feed.version) {
                    Startup::Exit => Checked::Exit,
                    Startup::Continue => Checked::Done,
                };
            }
        }
    }
    let _ = state.save(&state_path);
    Checked::Done
}

/// 取得した版を、次のサインインを待たずに適用してよいか。サインインからの時間が分からなければ待つ。
/// インストーラーもこの更新タスクを起動するので、launcher が起動してからの時間では決めない。
fn applies_now(since_sign_in: Option<Duration>, setup_running: bool) -> bool {
    !setup_running && since_sign_in.is_some_and(|since| since < APPLY_AFTER_SIGN_IN)
}

/// 取得の結果を記録する。取り直せなかったときは、同じ版の取得の記録を残す。
/// 同じ版を取り直せたときも適用の回数に数える（取得物が毎回消される場合に、繰り返し続けない）。
fn record_download(state: &mut State, version: Version, result: Result<String, Option<Reason>>) {
    let version = version.to_string();
    let previous = state
        .pending
        .take()
        .filter(|pending| pending.version == version);
    match result {
        Ok(sha256) => {
            state.pending = Some(Pending {
                attempts: previous.map_or(0, |pending| pending.attempts.saturating_add(1)),
                version,
                sha256,
                stage: Stage::Ready,
                at: now(),
            });
        }
        Err(Some(reason)) => {
            state.record_failure(
                &version,
                reason,
                "verification failed after download",
                now(),
            );
        }
        Err(None) => state.pending = previous,
    }
}

/// 取得して検証する。成功すれば SHA-256。版を弾くときは理由、やり直せる失敗は `None`。
fn download(
    dir: &Path,
    base: &http::Base,
    feed: &Feed,
    current: Version,
) -> Result<String, Option<Reason>> {
    let mut line = Vec::new();
    http::get(base, &feed.sha256, feed::MAX_SHA256_BYTES, &mut line).map_err(|_| None)?;
    let expected = feed::parse_sha256(&line, feed.version).ok_or(None)?;

    let setup = dir.join(feed::setup_file_name(feed.version));
    let part = part_path(&setup);
    let result = fetch(base, &feed.setup, &part)
        .and_then(|actual| {
            if actual == expected {
                std::fs::rename(&part, &setup)
            } else {
                Err(io::Error::other("sha256 mismatch"))
            }
        })
        .map_err(|_| None)
        .and_then(|()| {
            let file = system::open_protected(&setup).map_err(|_| None)?;
            let repair = needs_repair(current, installed::display_version().as_deref());
            trust::verify(&setup, &file, feed.version, current, repair).map_err(Some)
        });
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
        let _ = std::fs::remove_file(&setup);
    }
    result.map(|()| expected)
}

fn fetch(base: &http::Base, path: &str, part: &Path) -> io::Result<String> {
    let mut writer = HashingWriter {
        inner: File::create(part)?,
        hasher: Sha256::new(),
    };
    http::get(base, path, feed::MAX_SETUP_BYTES, &mut writer)?;
    writer.inner.sync_all()?;
    Ok(hex(&writer.hasher.finalize()))
}

struct HashingWriter {
    inner: File,
    hasher: Sha256,
}

impl Write for HashingWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buffer)?;
        self.hasher.update(&buffer[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn hash_file(file: &mut File) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(hex(&hasher.finalize()));
        }
        hasher.update(&buffer[..read]);
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn part_path(setup: &Path) -> PathBuf {
    let mut name = setup.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

/// 取得したインストーラーと書きかけを消す。使用中で消せないものは、次の機会に消す。
fn remove_downloads(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("kuzukey-setup-") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// 自動アップデートが有効か。設定ファイルがあるのに読めないときは `None`（切っているかもしれない）。
fn auto_update() -> Option<bool> {
    let Some(path) = shared::settings_path() else {
        return Some(true);
    };
    read_auto_update(&path)
}

fn read_auto_update(path: &Path) -> Option<bool> {
    match std::fs::read(path) {
        Ok(bytes) => Some(auto_update_enabled(Some(&bytes))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Some(true),
        Err(_) => None,
    }
}

/// 設定ファイルの `/update/auto_update`。無い・壊れているときは有効。メモ帳で保存した BOM は読み飛ばす。
fn auto_update_enabled(settings: Option<&[u8]>) -> bool {
    settings
        .and_then(shared::parse_settings_json)
        .and_then(|value| value.pointer("/update/auto_update")?.as_bool())
        .unwrap_or(true)
}

/// 未来の時刻（時計を戻した場合）は、期限切れとして扱う。
fn is_due(last_checked_at: u64, now: u64) -> bool {
    last_checked_at > now || now - last_checked_at >= CHECK_INTERVAL_SECS
}

#[derive(Debug, PartialEq, Eq)]
enum FeedAction {
    /// 何もしない（失敗した版、取得済み、適用の結果待ち）。
    Keep,
    /// 配信が適用できる版でないので、取得済みのものを捨てる。
    DropPending,
    Download,
}

fn after_feed(
    current: Version,
    feed: Version,
    display_version: Option<&str>,
    state: &State,
    downloaded: bool,
) -> FeedAction {
    let pending = state.pending.as_ref();
    if pending.is_some_and(|pending| pending.stage == Stage::Applying) {
        return FeedAction::Keep;
    }
    if !may_install(feed, current, needs_repair(current, display_version)) {
        return FeedAction::DropPending;
    }
    let ready = pending.is_some_and(|pending| pending.version == feed.to_string());
    if state.has_failed(feed) || (ready && downloaded) {
        return FeedAction::Keep;
    }
    FeedAction::Download
}

#[derive(Debug, PartialEq, Eq)]
enum StartupAction {
    Nothing,
    /// 適用していた版の結果。
    Conclude {
        installed: bool,
    },
    Discard,
    /// 自動アップデートの有効・無効が分からないので、取得したものを適用も破棄もしない。
    Keep,
    Apply(Version),
}

fn at_startup(
    current: Version,
    display_version: Option<&str>,
    auto_update: Option<bool>,
    state: &State,
    now: u64,
) -> StartupAction {
    let Some(pending) = state.pending.as_ref() else {
        return StartupAction::Nothing;
    };
    if pending.stage == Stage::Applying {
        if is_installed(&pending.version, current, display_version) {
            return StartupAction::Conclude { installed: true };
        }
        if is_running(pending, now) {
            return StartupAction::Keep;
        }
    }
    if pending.attempts >= MAX_ATTEMPTS {
        return StartupAction::Conclude { installed: false };
    }
    let repair = needs_repair(current, display_version);
    match Version::parse(&pending.version) {
        Some(version) if may_install(version, current, repair) && !state.has_failed(version) => {
            match auto_update {
                Some(true) => StartupAction::Apply(version),
                Some(false) => StartupAction::Discard,
                None => StartupAction::Keep,
            }
        }
        _ => StartupAction::Discard,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CURRENT_VERSION: Version = Version(0, 1, 0);
    const NEXT: Version = Version(0, 1, 1);

    fn with_pending(version: &str, stage: Stage) -> State {
        State {
            pending: Some(Pending {
                version: version.to_string(),
                sha256: String::new(),
                stage,
                at: 0,
                attempts: 0,
            }),
            ..State::default()
        }
    }

    #[test]
    fn checks_once_a_day_and_after_the_clock_went_back() {
        let day = CHECK_INTERVAL_SECS;
        assert!(is_due(0, day));
        assert!(!is_due(1000, 1000));
        assert!(!is_due(1000, 1000 + day - 1));
        assert!(is_due(1000, 1000 + day));
        assert!(is_due(1001, 1000));
    }

    #[test]
    fn a_download_is_applied_at_once_only_right_after_signing_in() {
        let just_before = APPLY_AFTER_SIGN_IN - Duration::from_secs(1);
        assert!(applies_now(Some(Duration::ZERO), false));
        assert!(applies_now(Some(just_before), false));
        assert!(!applies_now(Some(APPLY_AFTER_SIGN_IN), false));
        assert!(!applies_now(None, false));
        assert!(!applies_now(Some(Duration::ZERO), true));
    }

    #[test]
    fn auto_update_is_on_unless_explicitly_disabled() {
        for on in [
            None,
            Some(""),
            Some("{"),
            Some("{}"),
            Some(r#"{"update":{}}"#),
            Some(r#"{"update":null}"#),
            Some(r#"{"update":{"auto_update":"false"}}"#),
            Some(r#"{"update":{"auto_update":true}}"#),
        ] {
            assert!(auto_update_enabled(on.map(str::as_bytes)), "{on:?}");
        }
        assert!(!auto_update_enabled(Some(
            "\u{feff}{\"update\":{\"auto_update\":false}}".as_bytes()
        )));
        assert!(!auto_update_enabled(Some(
            br#"{"zenzai":1,"update":{"auto_update":false}}"#
        )));
        use std::os::windows::fs::OpenOptionsExt as _;
        let path = std::env::temp_dir().join(format!("kuzukey-auto-{}.json", std::process::id()));
        std::fs::write(&path, "{}").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert_eq!(read_auto_update(&path), None);
        drop(held);
        assert_eq!(read_auto_update(&path), Some(true));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn decides_what_to_do_with_the_published_version() {
        let empty = State::default();
        let decide = |feed, state: &State, downloaded| {
            after_feed(CURRENT_VERSION, feed, Some("0.1.0"), state, downloaded)
        };
        assert_eq!(
            decide(CURRENT_VERSION, &empty, false),
            FeedAction::DropPending
        );
        assert_eq!(
            decide(Version(0, 0, 9), &empty, false),
            FeedAction::DropPending
        );
        assert_eq!(decide(NEXT, &empty, false), FeedAction::Download);

        let ready = with_pending("0.1.1", Stage::Ready);
        assert_eq!(decide(NEXT, &ready, true), FeedAction::Keep);
        assert_eq!(decide(NEXT, &ready, false), FeedAction::Download);
        assert_eq!(
            decide(Version(0, 1, 2), &ready, false),
            FeedAction::Download
        );

        let mut failed = State::default();
        failed.record_failure("0.1.1", Reason::Publisher, "", 0);
        assert_eq!(decide(NEXT, &failed, false), FeedAction::Keep);
        assert_eq!(
            decide(Version(0, 1, 2), &failed, false),
            FeedAction::Download
        );

        let applying = with_pending("0.1.1", Stage::Applying);
        assert_eq!(decide(Version(0, 1, 2), &applying, false), FeedAction::Keep);

        let half = |display, state: &State| {
            after_feed(CURRENT_VERSION, CURRENT_VERSION, display, state, false)
        };
        assert_eq!(half(Some("0.0.9"), &empty), FeedAction::Download);
        assert_eq!(half(Some("0.1.0"), &empty), FeedAction::DropPending);
        let mut broken = State::default();
        broken.record_failure("0.1.0", Reason::Install, "", 0);
        assert_eq!(half(Some("0.0.9"), &broken), FeedAction::Keep);
    }

    #[test]
    fn an_unfinished_install_is_retried_up_to_three_times() {
        let applying = |attempts, at| {
            let mut state = with_pending("0.1.1", Stage::Applying);
            let pending = state.pending.as_mut().unwrap();
            pending.attempts = attempts;
            pending.at = at;
            state
        };
        let decide = |current, display, auto, state: &State, now| {
            at_startup(current, Some(display), Some(auto), state, now)
        };
        let old = |state: &State, now| decide(CURRENT_VERSION, "0.1.0", true, state, now);
        let failed = StartupAction::Conclude { installed: false };

        for attempts in 1..=MAX_ATTEMPTS {
            assert_eq!(
                old(&applying(attempts, 0), APPLY_GRACE_SECS - 1),
                StartupAction::Keep
            );
        }
        for attempts in [1, 2] {
            assert_eq!(
                old(&applying(attempts, 0), APPLY_GRACE_SECS),
                StartupAction::Apply(NEXT)
            );
        }
        assert_eq!(old(&applying(MAX_ATTEMPTS, 0), APPLY_GRACE_SECS), failed);
        assert_eq!(old(&applying(MAX_ATTEMPTS, 100), 0), failed);
        assert_eq!(old(&applying(1, 100), 0), StartupAction::Apply(NEXT));
        for now in [0, APPLY_GRACE_SECS] {
            assert_eq!(
                decide(NEXT, "0.1.1", true, &applying(MAX_ATTEMPTS, 0), now),
                StartupAction::Conclude { installed: true }
            );
        }
        assert_eq!(
            decide(NEXT, "0.1.0", true, &applying(1, 0), APPLY_GRACE_SECS),
            StartupAction::Apply(NEXT)
        );
        assert_eq!(
            decide(
                CURRENT_VERSION,
                "0.1.0",
                false,
                &applying(1, 0),
                APPLY_GRACE_SECS
            ),
            StartupAction::Discard
        );
    }

    /// 取得物が無いまま、起動時の適用を繰り返す。
    fn apply_without_the_installer(name: &str, state: &mut State, times: u32) {
        let dir = std::env::temp_dir().join(format!("kuzukey-apply-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for _ in 0..times {
            let started = apply(&dir, state, CURRENT_VERSION, NEXT);
            assert_eq!(started, Startup::Continue);
            *state = State::load(&dir.join(STATE_FILE)).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn next_startup(state: &State) -> StartupAction {
        at_startup(CURRENT_VERSION, Some("0.1.0"), Some(true), state, now())
    }

    #[test]
    fn a_missing_installer_is_not_counted_until_it_is_downloaded_again() {
        let mut state = with_pending("0.1.1", Stage::Ready);
        apply_without_the_installer("offline", &mut state, MAX_ATTEMPTS + 2);
        let pending = state.pending.as_ref().unwrap();
        assert_eq!((pending.stage, pending.attempts), (Stage::Ready, 0));
        record_download(&mut state, NEXT, Err(None));
        assert_eq!(state.pending.as_ref().unwrap().attempts, 0);
        assert_eq!(next_startup(&state), StartupAction::Apply(NEXT));
    }

    #[test]
    fn an_installer_that_disappears_every_time_is_given_up() {
        let mut state = State::default();
        record_download(&mut state, NEXT, Ok(String::new()));
        for attempts in 1..=MAX_ATTEMPTS {
            apply_without_the_installer("removed", &mut state, 1);
            assert_eq!(next_startup(&state), StartupAction::Apply(NEXT));
            record_download(&mut state, NEXT, Ok(String::new()));
            assert_eq!(state.pending.as_ref().unwrap().attempts, attempts);
        }
        assert_eq!(
            next_startup(&state),
            StartupAction::Conclude { installed: false }
        );
        record_download(&mut state, Version(0, 1, 2), Ok(String::new()));
        assert_eq!(state.pending.unwrap().attempts, 0);
    }

    #[test]
    fn decides_what_to_do_at_startup() {
        let decide = |display, auto: bool, state: &State| {
            at_startup(
                CURRENT_VERSION,
                display,
                Some(auto),
                state,
                APPLY_GRACE_SECS,
            )
        };
        assert_eq!(
            decide(None, true, &State::default()),
            StartupAction::Nothing
        );

        let ready = with_pending("0.1.1", Stage::Ready);
        assert_eq!(decide(None, true, &ready), StartupAction::Apply(NEXT));
        assert_eq!(decide(None, false, &ready), StartupAction::Discard);
        assert_eq!(
            at_startup(CURRENT_VERSION, None, None, &ready, 0),
            StartupAction::Keep
        );
        for old in ["0.1.0", "0.0.9", "broken"] {
            let state = with_pending(old, Stage::Ready);
            let decided = decide(Some("0.1.0"), true, &state);
            assert_eq!(decided, StartupAction::Discard, "{old}");
        }
        let mut failed = ready.clone();
        failed.record_failure("0.1.1", Reason::Spawn, "", 0);
        assert_eq!(decide(None, true, &failed), StartupAction::Discard);

        let mut done = with_pending("0.1.0", Stage::Applying);
        done.pending.as_mut().unwrap().attempts = MAX_ATTEMPTS;
        let installed = StartupAction::Conclude { installed: true };
        let not_installed = StartupAction::Conclude { installed: false };
        assert_eq!(decide(Some("0.1.0-alpha.1"), true, &done), installed);
        assert_eq!(decide(Some("0.1.0"), false, &done), installed);
        assert_eq!(decide(Some("0.0.9"), true, &done), not_installed);
        assert_eq!(decide(None, true, &done), not_installed);
        let mut unchanged = with_pending("0.1.1", Stage::Applying);
        unchanged.pending.as_mut().unwrap().attempts = MAX_ATTEMPTS;
        assert_eq!(decide(Some("0.1.1"), true, &unchanged), not_installed);
    }
}
