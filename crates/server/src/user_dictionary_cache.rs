//! ユーザー辞書を LOUDS のファイルにして、内容ごとのフォルダーに置く。
//!
//! エンジンの動的ユーザー辞書は打鍵ごとに全語を調べるので、語が多いと重い。LOUDS にすると
//! 読みの前方一致で引ける（ADR-033）。フォルダーの名前は内容のハッシュで、同じ内容なら作り直さない。

use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use kana_kanji_converter::converter_api::KanaKanjiConverter;
use kana_kanji_converter::dictionary_management::data_structure::{Louds, LoudsFiles};
use kana_kanji_converter::dictionary_management::entry::DicdataElement;
use sha2::{Digest, Sha256};

/// フォルダーの作り方（ファイルの形）を変えたときに上げる。上げると古いフォルダーは使われない。
const FORMAT_VERSION: u32 = 2;

/// 書き出しが済んだ印のファイル。これがあるフォルダーだけを使う。
const COMPLETE_FILE: &str = "complete";

/// 作りかけのフォルダーの名前の頭。
const TEMPORARY_PREFIX: &str = ".tmp-";

/// 作りかけのフォルダーを、別のプロセスが作っているかもしれないとして残す時間。
const TEMPORARY_GRACE: Duration = Duration::from_secs(10 * 60);

const RENAME_ATTEMPTS: u32 = 3;
const RENAME_INTERVAL: Duration = Duration::from_millis(100);

/// 語と短縮よみ（LOUDS に書けるもの）から、キャッシュのフォルダーの名前を決める。
/// 内容・`charID.chid`・この版の形式とアプリの版が同じなら同じ名前になる。
pub fn cache_key(char_id: &[u8], words: &[DicdataElement], shortcuts: &[DicdataElement]) -> String {
    cache_key_for(env!("CARGO_PKG_VERSION"), char_id, words, shortcuts)
}

fn cache_key_for(
    app_version: &str,
    char_id: &[u8],
    words: &[DicdataElement],
    shortcuts: &[DicdataElement],
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"kuzukey-user-dictionary-louds");
    hasher.update(FORMAT_VERSION.to_le_bytes());
    let version = app_version.as_bytes();
    hasher.update((version.len() as u64).to_le_bytes());
    hasher.update(version);
    hasher.update((char_id.len() as u64).to_le_bytes());
    hasher.update(char_id);
    for (kind, entries) in [(0_u8, words), (1_u8, shortcuts)] {
        for entry in entries {
            hasher.update([kind]);
            hasher.update(entry.ruby.as_bytes());
            hasher.update([0]);
            hasher.update(entry.word.as_bytes());
            hasher.update([0]);
            hasher.update(entry.lcid.to_le_bytes());
            hasher.update(entry.rcid.to_le_bytes());
            hasher.update(entry.mid.to_le_bytes());
            hasher.update(entry.value().to_bits().to_le_bytes());
        }
    }
    hasher
        .finalize()
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_complete(directory: &Path) -> bool {
    directory.join(COMPLETE_FILE).is_file()
}

/// `path` を消す。リンク（シンボリックリンク・ジャンクション）は、中身をたどらずリンクだけを消す。
///
/// キャッシュのフォルダー（名前が `.tmp-` で始まらないもの）は、消す途中で止まっても `complete` だけが
/// 残って欠けたフォルダーが使われることのないよう、まず同じ場所の `.tmp-del-…` に付け替えてから消す。
/// 付け替えられないときは何も消さず `Err` を返す。消し損ねた `.tmp-*` は `remove_stale` が後で消す。
fn remove_entry(path: &Path) -> io::Result<()> {
    static SEQUENCE: AtomicU32 = AtomicU32::new(0);
    let file_type = fs::symlink_metadata(path)?.file_type();
    if file_type.is_symlink() {
        // ディレクトリへのリンクは remove_dir、ファイルへのリンクは remove_file で消える
        return fs::remove_dir(path).or_else(|_| fs::remove_file(path));
    }
    if !file_type.is_dir() {
        return fs::remove_file(path);
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let Some(parent) = path
        .parent()
        .filter(|_| !name.starts_with(TEMPORARY_PREFIX))
    else {
        return fs::remove_dir_all(path);
    };
    let trash = parent.join(format!(
        "{TEMPORARY_PREFIX}del-{name}-{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    fs::rename(path, &trash)?;
    // ここで止まっても、残るのは `.tmp-del-…` だけ
    let _ = fs::remove_dir_all(&trash);
    Ok(())
}

/// `root` が本物のフォルダー（リンクでもファイルでもない）か、まだ無いことを確かめる。
fn check_root(root: &Path) -> io::Result<()> {
    match fs::symlink_metadata(root) {
        Ok(metadata) if metadata.file_type().is_dir() => Ok(()),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the user dictionary cache root is not a plain directory",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn write_into(
    converter: &KanaKanjiConverter,
    directory: &Path,
    words: &[DicdataElement],
    shortcuts: &[DicdataElement],
) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    converter.export_user_dictionary(words, shortcuts, directory)?;
    // `complete` だけが確定して中身が失われないように、先に書き出した全ファイルを確定させる
    let mut record = FORMAT_VERSION.to_string();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        kana_kanji_converter::file_system::sync_file(&entry.path())?;
        record.push_str(&format!(
            "\n{}\t{}",
            entry.file_name().to_string_lossy(),
            entry.metadata()?.len()
        ));
    }
    shared::write_atomically(&directory.join(COMPLETE_FILE), &record)
}

/// 変換結果を調べた結果。
#[derive(Debug, PartialEq)]
enum Check {
    Usable,
    /// 壊れているか、あるはずなのに無い
    Broken,
    /// 読めないファイルがある（ほかのプロセスが掴んでいるなど）。壊れているかは分からない
    Unreadable(PathBuf),
}

/// `file` が開いて読めるか。無い場合も、掴まれてはいないので読めるとする。
pub fn is_readable(file: &Path) -> bool {
    match read_start(file) {
        Ok(()) => true,
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

/// 中身の全部は読まずに、開いて読めることを確かめる。
fn read_start(file: &Path) -> io::Result<()> {
    fs::File::open(file)?.read(&mut [0]).map(drop)
}

/// 完成の記録（`complete`）にある全ファイルの大きさと読めること、LOUDS の形を調べる。
fn check(directory: &Path, words: &[DicdataElement], shortcuts: &[DicdataElement]) -> Check {
    let complete = directory.join(COMPLETE_FILE);
    let record = match fs::read_to_string(&complete) {
        Ok(record) => record,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Check::Broken,
        Err(error) if error.kind() == io::ErrorKind::InvalidData => return Check::Broken,
        Err(_) => return Check::Unreadable(complete),
    };
    let mut lines = record.lines();
    if lines.next() != Some(FORMAT_VERSION.to_string().as_str()) {
        return Check::Broken;
    }
    let mut result = Check::Usable;
    for line in lines {
        let Some((name, size)) = line.split_once('\t') else {
            return Check::Broken;
        };
        let file = directory.join(name);
        let size_matches = fs::metadata(&file).and_then(|metadata| {
            read_start(&file)?;
            Ok(Ok(metadata.len()) == size.parse())
        });
        match size_matches {
            Ok(true) => {}
            Ok(false) => result = Check::Broken,
            Err(error) if error.kind() == io::ErrorKind::NotFound => result = Check::Broken,
            Err(_) => return Check::Unreadable(file),
        }
    }
    // 語が無い方のファイルは、書き出さない
    for (entries, base_name) in [(words, "user"), (shortcuts, "user_shortcuts")] {
        if entries.is_empty() {
            continue;
        }
        match Louds::check_user_files(directory, base_name) {
            Ok(LoudsFiles::Valid) => {}
            Ok(LoudsFiles::Missing | LoudsFiles::Invalid) => result = Check::Broken,
            Err(_) => return Check::Unreadable(directory.join(format!("{base_name}.louds"))),
        }
    }
    result
}

/// `prepare` が使える変換結果を返せなかった理由。
#[derive(Debug)]
pub enum PrepareError {
    /// このファイルが読めなくて、調べられなかった。消さず、作り直していない
    Unreadable(PathBuf),
    Failed(io::Error),
}

impl From<io::Error> for PrepareError {
    fn from(error: io::Error) -> Self {
        Self::Failed(error)
    }
}

impl std::fmt::Display for PrepareError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable(_) => formatter.write_str("the cache cannot be read"),
            Self::Failed(error) => error.fmt(formatter),
        }
    }
}

#[cfg(test)]
type Hook = Box<dyn FnMut(&Path)>;

#[cfg(test)]
thread_local! {
    /// テストで、書き出した直後の一時フォルダーに割り込む。
    pub(crate) static AFTER_WRITE: std::cell::RefCell<Option<Hook>> = std::cell::RefCell::new(None);
}

/// 語と短縮よみ（`split_user_dictionary_entries` で LOUDS に書けると分かったもの）を、`root` の下の
/// 内容ごとのフォルダーに LOUDS で書き出し、そのフォルダーを返す。書き出し済みで壊れていなければ作り直さない。
///
/// # Errors
/// 使えると確かめられる変換結果を返せないとき（[`PrepareError`]）。
pub fn prepare(
    converter: &KanaKanjiConverter,
    root: &Path,
    char_id: &[u8],
    words: &[DicdataElement],
    shortcuts: &[DicdataElement],
) -> Result<PathBuf, PrepareError> {
    let key = cache_key(char_id, words, shortcuts);
    prepare_with(root, &key, words, shortcuts, &|directory| {
        write_into(converter, directory, words, shortcuts)
    })
}

fn prepare_with(
    root: &Path,
    key: &str,
    words: &[DicdataElement],
    shortcuts: &[DicdataElement],
    write: &dyn Fn(&Path) -> io::Result<()>,
) -> Result<PathBuf, PrepareError> {
    // 書き出した直後でも壊れていたフォルダー。読み直しのたびに作り直さない
    static UNFIXABLE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    let unfixable = || UNFIXABLE.lock().unwrap_or_else(PoisonError::into_inner);
    let still_broken = || io::Error::other("the rewritten user dictionary cache is broken");
    check_root(root)?;
    let directory = root.join(key);
    // 完成したフォルダーがあり、壊れていなければ、その結果（使えるか、調べられないか）
    let existing = || {
        if !is_complete(&directory) {
            return None;
        }
        match check(&directory, words, shortcuts) {
            Check::Usable => Some(Ok(directory.clone())),
            Check::Unreadable(file) => Some(Err(PrepareError::Unreadable(file))),
            Check::Broken => None,
        }
    };
    if let Some(result) = existing() {
        return result;
    }
    if unfixable().contains(&directory) {
        return Err(still_broken().into());
    }
    fs::create_dir_all(root)?;
    // 掴まれて消し残した前の回のフォルダーに、次の回を妨げさせない（後で remove_stale が消す）
    static SEQUENCE: AtomicU32 = AtomicU32::new(0);
    let temporary = root.join(format!(
        "{TEMPORARY_PREFIX}{key}-{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    if fs::symlink_metadata(&temporary).is_ok() {
        remove_entry(&temporary)?;
    }
    if let Err(error) = write(&temporary) {
        let _ = remove_entry(&temporary);
        return Err(error.into());
    }
    #[cfg(test)]
    AFTER_WRITE.with_borrow_mut(|hook| {
        if let Some(hook) = hook {
            hook(&temporary);
        }
    });
    match check(&temporary, words, shortcuts) {
        Check::Usable => {}
        Check::Broken => {
            unfixable().push(directory.clone());
            let _ = remove_entry(&temporary);
            return Err(still_broken().into());
        }
        // 書いた直後のファイルが掴まれている。次の読み直しで書き直す
        Check::Unreadable(file) => {
            let _ = remove_entry(&temporary);
            return Err(PrepareError::Unreadable(file));
        }
    }
    // 別のプロセスが先に同じ内容を完成させていたら、それを使う
    if let Some(result) = existing() {
        let _ = remove_entry(&temporary);
        return result;
    }
    // 壊れたフォルダーや、書き出しの途中で終わったフォルダーが同じ名前で残っていると、名前を付け替えられない
    if fs::symlink_metadata(&directory).is_ok() {
        let _ = remove_entry(&directory);
    }
    let mut result = fs::rename(&temporary, &directory);
    for _ in 1..RENAME_ATTEMPTS {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(RENAME_INTERVAL);
        result = fs::rename(&temporary, &directory);
    }
    let Err(error) = result else {
        return Ok(directory);
    };
    let _ = remove_entry(&temporary);
    // 別のプロセスが先に同じ内容を置いたなら、それを使う。置き換えられなかった壊れた方は使わない
    existing().unwrap_or_else(|| Err(error.into()))
}

/// `root` の中の、`keep`（フォルダーの名前）以外を消す。エラーは無視する。
/// 作りかけのフォルダーは、更新から 10 分以内なら残す。
pub fn remove_stale(root: &Path, keep: Option<&str>) {
    remove_stale_with_grace(root, keep, TEMPORARY_GRACE);
}

fn remove_stale_with_grace(root: &Path, keep: Option<&str>, grace: Duration) {
    if check_root(root).is_err() {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if keep == Some(name.as_ref()) {
            continue;
        }
        let path = entry.path();
        if name.starts_with(TEMPORARY_PREFIX) && is_recent(&path, grace) {
            continue;
        }
        let _ = remove_entry(&path);
    }
}

/// 更新から `grace` 以内か。調べられないときは新しいものとして残す。
fn is_recent(path: &Path, grace: Duration) -> bool {
    let Ok(modified) = fs::symlink_metadata(path).and_then(|metadata| metadata.modified()) else {
        return true;
    };
    SystemTime::now()
        .duration_since(modified)
        .map_or(true, |age| age < grace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kana_kanji_converter::dictionary_management::entry::{
        CIDData, DicdataElementMetadata, MIDData,
    };
    const CHAR_ID: &[u8] = "アイウ".as_bytes();

    fn element(word: &str, ruby: &str) -> DicdataElement {
        DicdataElement::with_cid(
            word,
            ruby,
            CIDData::固有名詞.cid(),
            MIDData::一般.mid(),
            -5.0,
            0.0,
            DicdataElementMetadata::EMPTY,
        )
    }

    fn converter() -> KanaKanjiConverter {
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
        );
        KanaKanjiConverter::with_dictionary_url(&directory, false)
    }

    /// 使い終わったら消す、リポジトリの外の一時フォルダー。
    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "kuzukey-udcache-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// `link` から `target` へのディレクトリのリンクを作る。Windows では権限が要らないジャンクション。
    fn make_directory_link(link: &Path, target: &Path) -> bool {
        #[cfg(windows)]
        {
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .is_ok_and(|output| output.status.success())
        }
        #[cfg(not(windows))]
        {
            std::os::unix::fs::symlink(target, link).is_ok()
        }
    }

    fn base() -> (Vec<DicdataElement>, Vec<DicdataElement>) {
        (
            vec![element("亜", "ア"), element("伊", "イ")],
            vec![element("宇", "ウ")],
        )
    }

    #[test]
    fn key_changes_with_every_input() {
        let (words, shortcuts) = base();
        let key = cache_key(CHAR_ID, &words, &shortcuts);
        assert_eq!(key.len(), 32);
        assert_eq!(key, cache_key(CHAR_ID, &words, &shortcuts));
        // アプリの版を固定して、ハッシュの入れ方が変わっていないことを確かめる
        assert_eq!(
            cache_key_for("1.0.1", CHAR_ID, &words, &shortcuts),
            "22b431010536689af3d22471f01bd592"
        );
        // アプリの版が変わると、鍵も変わる（今の版とは比べない。版を上げたときに落ちるため）
        assert_ne!(
            cache_key_for("1.0.1", CHAR_ID, &words, &shortcuts),
            cache_key_for("1.0.2", CHAR_ID, &words, &shortcuts)
        );
        let mut keys = vec![
            cache_key(b"other", &words, &shortcuts),
            cache_key(CHAR_ID, &[], &[]),
        ];
        // 語の欄
        for changed in [
            DicdataElement::with_cid(
                "亜x",
                "ア",
                1285,
                1,
                -5.0,
                0.0,
                DicdataElementMetadata::EMPTY,
            ),
            DicdataElement::with_cid(
                "亜",
                "イ",
                1285,
                1,
                -5.0,
                0.0,
                DicdataElementMetadata::EMPTY,
            ),
        ] {
            let mut words = words.clone();
            words[0] = changed;
            keys.push(cache_key(CHAR_ID, &words, &shortcuts));
        }
        let mut changed = words.clone();
        changed[0].lcid += 1;
        keys.push(cache_key(CHAR_ID, &changed, &shortcuts));
        let mut changed = words.clone();
        changed[0].rcid += 1;
        keys.push(cache_key(CHAR_ID, &changed, &shortcuts));
        let mut changed = words.clone();
        changed[0].mid += 1;
        keys.push(cache_key(CHAR_ID, &changed, &shortcuts));
        let mut changed = words.clone();
        changed[0].base_value = -4.0;
        keys.push(cache_key(CHAR_ID, &changed, &shortcuts));
        // 順序
        let mut reversed = words.clone();
        reversed.reverse();
        keys.push(cache_key(CHAR_ID, &reversed, &shortcuts));
        // 語と短縮よみの区別
        keys.push(cache_key(
            CHAR_ID,
            &words[..1],
            &[words[1].clone(), shortcuts[0].clone()],
        ));
        keys.push(cache_key(
            CHAR_ID,
            &[],
            &[words.clone(), shortcuts.clone()].concat(),
        ));
        for (index, other) in keys.iter().enumerate() {
            assert_ne!(*other, key, "case {index}");
        }
        let mut unique = keys.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), keys.len(), "all variants differ");
    }

    #[test]
    fn prepare_writes_louds_and_reuses_it() {
        let temp = Temp::new();
        let converter = converter();
        let (words, shortcuts) = base();
        let root = temp.0.join("root");
        let directory = prepare(&converter, &root, CHAR_ID, &words, &shortcuts).unwrap();
        assert_eq!(
            directory.file_name().unwrap().to_string_lossy(),
            cache_key(CHAR_ID, &words, &shortcuts)
        );
        assert!(directory.join("user.louds").is_file());
        assert!(directory.join("user_shortcuts.louds").is_file());
        assert!(fs::read_to_string(directory.join(COMPLETE_FILE))
            .unwrap()
            .starts_with(&format!("{FORMAT_VERSION}\nuser")));
        assert!(!fs::read_dir(&root).unwrap().flatten().any(|entry| entry
            .file_name()
            .to_string_lossy()
            .starts_with(TEMPORARY_PREFIX)));

        // 2 回目は作り直さない
        fs::write(directory.join("marker"), "x").unwrap();
        let again = prepare(&converter, &root, CHAR_ID, &words, &shortcuts).unwrap();
        assert_eq!(again, directory);
        assert!(directory.join("marker").is_file());
    }

    #[test]
    fn a_lost_or_truncated_word_file_is_rebuilt() {
        let temp = Temp::new();
        let converter = converter();
        let (words, shortcuts) = base();
        let root = temp.0.join("root");
        let directory = prepare(&converter, &root, CHAR_ID, &words, &shortcuts).unwrap();
        let files: Vec<PathBuf> = fs::read_dir(&directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|x| x == "loudstxt3"))
            .collect();
        assert!(!files.is_empty());
        for file in files {
            let written = fs::read(&file).unwrap();
            for broken in [Some(&written[..written.len() - 1]), None] {
                match broken {
                    Some(bytes) => fs::write(&file, bytes).unwrap(),
                    None => fs::remove_file(&file).unwrap(),
                }
                prepare(&converter, &root, CHAR_ID, &words, &shortcuts).unwrap();
                assert_eq!(fs::read(&file).unwrap(), written, "{}", file.display());
            }
        }
    }

    #[test]
    fn a_broken_or_lost_louds_is_rebuilt() {
        let temp = Temp::new();
        let converter = converter();
        let (words, shortcuts) = base();
        let root = temp.0.join("root");
        let directory = prepare(&converter, &root, CHAR_ID, &words, &shortcuts).unwrap();
        for name in ["user.louds", "user_shortcuts.louds"] {
            let file = directory.join(name);
            let written = fs::read(&file).unwrap();
            for broken in [Some(&written[..written.len() - 1]), None] {
                match broken {
                    Some(bytes) => fs::write(&file, bytes).unwrap(),
                    None => fs::remove_file(&file).unwrap(),
                }
                let again = prepare(&converter, &root, CHAR_ID, &words, &shortcuts).unwrap();
                assert_eq!(again, directory);
                assert_eq!(fs::read(&file).unwrap(), written, "{name}");
            }
        }
    }

    /// ほかのファイルが開かれていて置き換えられない間は、壊れた方を使えるものとして返さない。
    #[cfg(windows)]
    #[test]
    fn a_broken_louds_that_cannot_be_replaced_is_an_error() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = Temp::new();
        let converter = converter();
        let (words, shortcuts) = base();
        let root = temp.0.join("root");
        let directory = prepare(&converter, &root, CHAR_ID, &words, &shortcuts).unwrap();
        let file = directory.join("user.louds");
        let written = fs::read(&file).unwrap();
        fs::write(&file, "x").unwrap();
        fs::write(directory.join("other"), "x").unwrap();
        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(directory.join("other"))
            .unwrap();
        assert!(prepare(&converter, &root, CHAR_ID, &words, &shortcuts).is_err());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        drop(locked);
        prepare(&converter, &root, CHAR_ID, &words, &shortcuts).unwrap();
        assert_eq!(fs::read(&file).unwrap(), written);
    }

    /// 無いのが正しい LOUDS（語や短縮よみが 1 つも無い方）のために作り直さない。
    #[test]
    fn a_louds_that_is_not_expected_is_not_rebuilt() {
        let temp = Temp::new();
        let converter = converter();
        let (words, shortcuts) = base();
        let root = temp.0.join("root");
        let cases: [(&[DicdataElement], &[DicdataElement]); 3] =
            [(&words, &[]), (&[], &shortcuts), (&[], &[])];
        for (words, shortcuts) in cases {
            let directory = prepare(&converter, &root, CHAR_ID, words, shortcuts).unwrap();
            fs::write(directory.join("marker"), "x").unwrap();
            prepare(&converter, &root, CHAR_ID, words, shortcuts).unwrap();
            assert!(directory.join("marker").is_file());
        }
    }

    #[test]
    fn a_louds_that_is_still_broken_after_writing_is_not_rewritten() {
        let temp = Temp::new();
        let (words, shortcuts) = base();
        let root = temp.0.join("root");
        let writes = AtomicU32::new(0);
        let write = |directory: &Path| {
            writes.fetch_add(1, Ordering::Relaxed);
            fs::create_dir_all(directory)?;
            fs::write(directory.join(COMPLETE_FILE), "1")
        };
        for _ in 0..3 {
            assert!(prepare_with(&root, "key", &words, &shortcuts, &write).is_err());
        }
        assert_eq!(writes.load(Ordering::Relaxed), 1);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    }

    /// ほかのプロセスが掴んでいて読めないだけなら、消さず、作り直さない。
    #[cfg(windows)]
    #[test]
    fn a_louds_that_cannot_be_read_is_kept() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = Temp::new();
        let converter = converter();
        let (words, shortcuts) = base();
        let root = temp.0.join("root");
        let directory = prepare(&converter, &root, CHAR_ID, &words, &shortcuts).unwrap();
        fs::write(directory.join("marker"), "x").unwrap();
        // もう一方が壊れていても、読めないファイルがある間は手を付けない
        fs::write(directory.join("user_shortcuts.louds"), "x").unwrap();
        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(directory.join("user.louds"))
            .unwrap();
        assert!(prepare(&converter, &root, CHAR_ID, &words, &shortcuts).is_err());
        assert!(directory.join("marker").is_file());
        drop(locked);
    }

    #[test]
    fn changed_content_makes_a_new_folder_and_stale_ones_are_removed() {
        let temp = Temp::new();
        let converter = converter();
        let (words, shortcuts) = base();
        let root = temp.0.join("root");
        let old = prepare(&converter, &root, CHAR_ID, &words, &shortcuts).unwrap();
        let new_words = vec![element("亜", "ア")];
        let new = prepare(&converter, &root, CHAR_ID, &new_words, &[]).unwrap();
        assert_ne!(old, new);
        assert!(!new.join("user_shortcuts.louds").exists());
        remove_stale(&root, new.file_name().unwrap().to_str());
        assert!(!old.exists());
        assert!(new.is_dir());
    }

    #[test]
    fn incomplete_folder_is_rebuilt_and_old_temporary_ones_are_removed() {
        let temp = Temp::new();
        let converter = converter();
        let (words, shortcuts) = base();
        let root = temp.0.join("root");
        let key = cache_key(CHAR_ID, &words, &shortcuts);
        // complete が無いフォルダー
        fs::create_dir_all(root.join(&key)).unwrap();
        fs::write(root.join(&key).join("marker"), "x").unwrap();
        let directory = prepare(&converter, &root, CHAR_ID, &words, &shortcuts).unwrap();
        assert!(directory.join(COMPLETE_FILE).is_file());
        assert!(directory.join("user.louds").is_file());
        assert!(!directory.join("marker").exists());

        // 作りかけは、新しければ残り、古ければ消える
        let fresh = root.join(format!("{TEMPORARY_PREFIX}fresh-1"));
        let old = root.join(format!("{TEMPORARY_PREFIX}old-1"));
        fs::create_dir_all(&fresh).unwrap();
        fs::create_dir_all(&old).unwrap();
        remove_stale(&root, Some(&key));
        assert!(fresh.is_dir());
        assert!(old.is_dir());
        // 猶予を過ぎれば、作りかけも消える
        remove_stale_with_grace(&root, Some(&key), Duration::ZERO);
        assert!(!fresh.exists());
        assert!(!old.exists());
        assert!(directory.is_dir());
    }

    #[test]
    fn root_that_is_a_file_is_an_error() {
        let temp = Temp::new();
        let converter = converter();
        let (words, shortcuts) = base();
        let root = temp.0.join("root");
        fs::write(&root, "not a directory").unwrap();
        assert!(prepare(&converter, &root, CHAR_ID, &words, &shortcuts).is_err());
        assert!(root.is_file());
    }

    #[test]
    fn stale_removal_does_not_follow_links() {
        let temp = Temp::new();
        let outside = temp.0.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep.txt"), "x").unwrap();
        let root = temp.0.join("root");
        fs::create_dir_all(&root).unwrap();
        let link = root.join("link");
        assert!(make_directory_link(&link, &outside), "cannot create a link");
        remove_stale(&root, None);
        assert!(outside.join("keep.txt").is_file());
        assert!(fs::symlink_metadata(&link).is_err());
    }

    /// 消す途中で止まっても、`complete` だけが残って欠けたフォルダーが使われることはない
    /// （付け替えられなければ手を付けず、付け替えたら元の名前は無くなる）。
    #[cfg(windows)]
    #[test]
    fn a_locked_cache_folder_is_never_left_half_deleted() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = Temp::new();
        let root = temp.0.join("root");
        let directory = root.join("0123456789abcdef0123456789abcdef");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join(COMPLETE_FILE), "1").unwrap();
        fs::write(directory.join("user.louds"), "x").unwrap();
        // 最後に消される名前のファイルを、共有なしで開いておく（消せない）
        let locked = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(directory.join("zz"))
            .unwrap();
        remove_stale(&root, None);
        if directory.exists() {
            assert!(directory.join(COMPLETE_FILE).is_file());
            assert!(directory.join("user.louds").is_file());
        }
        drop(locked);
        remove_stale_with_grace(&root, None, Duration::ZERO);
        assert!(!directory.exists());
        assert!(fs::read_dir(&root).unwrap().next().is_none());
    }

    #[test]
    fn root_that_is_a_link_is_an_error_and_its_target_is_untouched() {
        let temp = Temp::new();
        let converter = converter();
        let (words, shortcuts) = base();
        let outside = temp.0.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep.txt"), "x").unwrap();
        let root = temp.0.join("root");
        assert!(make_directory_link(&root, &outside), "cannot create a link");
        assert!(prepare(&converter, &root, CHAR_ID, &words, &shortcuts).is_err());
        remove_stale(&root, None);
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
        assert!(outside.join("keep.txt").is_file());
    }
}
