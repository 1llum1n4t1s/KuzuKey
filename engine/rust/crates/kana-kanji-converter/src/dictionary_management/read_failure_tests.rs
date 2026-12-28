//! 読み取りの失敗（ほかのプロセスが掴んでいるなど）の間に作った値を覚えないことと、
//! 起動時に読めなかったファイルをあとで読み直すことを固定する。掴むのは Windows の共有モードで再現する。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。一時フォルダーの操作で、失敗したらテストが失敗してよい"
)]

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use swift_utils::Character;

use super::DicdataStore;
use crate::converter_api::converter_behavior_semantics::ReplacementTarget;
use crate::converter_api::replacer::TextReplacer;
use crate::converter_api::{ConvertRequestOptions, KanaKanjiConverter};
use crate::dictionary_management::affinity::{ScoreTable, tables_to_bytes};
use crate::dictionary_management::data_structure::DictionaryBuilder;
use crate::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use crate::dictionary_management::learning_type::LearningType;
use crate::input_management::{ComposingText, InputStyle};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TmpDir(PathBuf);

impl TmpDir {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("ReadFailure-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).expect("create tmp dir");
        Self(path)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn lock_file(path: &Path) -> fs::File {
    fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .expect("lock")
}

fn lock_all(directory: &Path, extension: &str) -> Vec<fs::File> {
    let locks: Vec<fs::File> = fs::read_dir(directory)
        .expect("read dir")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.extension().is_some_and(|e| e == extension))
        .map(|path| lock_file(&path))
        .collect();
    assert!(!locks.is_empty(), "{extension}");
    locks
}

fn noun(word: &str, ruby: &str) -> DicdataElement {
    DicdataElement::with_cid(
        word,
        ruby,
        CIDData::一般名詞.cid(),
        MIDData::一般.mid(),
        -10.0,
        0.0,
        DicdataElementMetadata::EMPTY,
    )
}

/// `ガ`・`ク` だけの文字表と、標準の辞書（`学`）を持つ辞書のフォルダー
fn small_dictionary() -> TmpDir {
    let dir = TmpDir::new();
    let louds_dir = dir.0.join("louds");
    fs::create_dir_all(&louds_dir).expect("create louds dir");
    fs::write(louds_dir.join("charID.chid"), "\0ガク").expect("chid");
    let char2_u8 = DictionaryBuilder::char_id_map("\0ガク");
    DictionaryBuilder::export_dictionary(
        &[noun("学", "ガク")],
        &louds_dir,
        "",
        true,
        &char2_u8,
        None,
    )
    .expect("export");
    dir
}

/// 名詞の連接と文末の点を持つ `cb` を足す
fn add_cc_line(dir: &Path) -> PathBuf {
    let path = dir.join(format!("cb/{}.binary", CIDData::一般名詞.cid()));
    fs::create_dir_all(dir.join("cb")).expect("cb");
    let mut line = (-1_i32).to_ne_bytes().to_vec();
    line.extend((-3.0_f32).to_ne_bytes());
    fs::write(&path, line).expect("write cc");
    path
}

fn request(converter: &mut KanaKanjiConverter, dir: &Path) -> Vec<String> {
    let mut options = ConvertRequestOptions::default_options();
    options.learning_type = LearningType::Nothing;
    options.memory_directory_url = dir.join("memory");
    options.shared_container_url = dir.join("shared");
    let mut text = ComposingText::default();
    text.insert_str_at_cursor_position("がく", &InputStyle::Direct);
    converter
        .request_candidates(&text, &options)
        .main_results
        .into_iter()
        .map(|candidate| candidate.text)
        .collect()
}

fn found(words: &[String]) -> bool {
    words.iter().any(|word| word == "学")
}

#[test]
fn lattice_and_memo_of_a_failed_read_are_not_reused() {
    let dir = small_dictionary();
    let mut converter = KanaKanjiConverter::with_dictionary_url(&dir.0, false);
    let memo = Arc::clone(converter.zenzai_memoization_cache());
    let locks = lock_all(&dir.0.join("louds"), "louds");
    assert!(!found(&request(&mut converter, &dir.0)));
    drop(locks);
    assert!(found(&request(&mut converter, &dir.0)));
    assert!(!Arc::ptr_eq(&memo, converter.zenzai_memoization_cache()));
}

#[test]
fn reading_value_of_a_failed_read_is_not_kept() {
    let dir = small_dictionary();
    let mut store = DicdataStore::new(&dir.0, false);
    let mut state = store.prepare_state();
    let locks = lock_all(&dir.0.join("louds"), "loudstxt3");
    store.reading_value("ガク", &mut state);
    drop(locks);
    assert_eq!(
        store.reading_value("ガク", &mut state).map(|value| value.1),
        Some("学".to_owned())
    );
}

#[test]
fn left_context_of_a_failed_read_is_not_kept() {
    let dir = small_dictionary();
    let cc = add_cc_line(&dir.0);
    let mut store = DicdataStore::new(&dir.0, false);
    store.eos = true;
    let mut state = store.prepare_state();
    let lock = lock_file(&cc);
    store.set_left(&[noun("学", "ガク")], &mut state);
    drop(lock);
    assert!(store.last_left.is_none());
    store.set_left(&[noun("学", "ガク")], &mut state);
    assert!(store.last_left.is_some());
}

#[test]
fn predictions_ranked_during_a_failed_read_are_not_kept() {
    let dir = small_dictionary();
    // 予測の順位は、文頭からの連接で決める
    let cc = add_cc_line(&dir.0).with_file_name(format!("{}.binary", CIDData::Bos.cid()));
    fs::copy(
        cc.with_file_name(format!("{}.binary", CIDData::一般名詞.cid())),
        &cc,
    )
    .expect("copy cc");
    let mut store = DicdataStore::new(&dir.0, false);
    store.eos = true;
    let mut state = store.prepare_state();
    let lock = lock_file(&cc);
    store.get_word_predictions("ガ", &mut state, false, 10);
    drop(lock);
    assert!(store.word_predictions.is_empty());
    store.get_word_predictions("ガ", &mut state, false, 10);
    assert!(!store.word_predictions.is_empty());
}

/// server がユーザー辞書を分ける前に呼ぶ。間を空けずに読み直す
#[test]
fn unread_character_table_can_be_read_again_on_request() {
    let dir = small_dictionary();
    let lock = lock_file(&dir.0.join("louds/charID.chid"));
    let mut converter = KanaKanjiConverter::with_dictionary_url(&dir.0, false);
    assert!(!converter.retry_unread_files());
    drop(lock);
    assert!(converter.retry_unread_files());
    let (writable, others) = converter.split_user_dictionary_entries(vec![noun("学", "ガク")]);
    assert_eq!((writable.len(), others.len()), (1, 0));
}

#[test]
fn locked_emoji_dictionary_is_read_again_later() {
    let dir = TmpDir::new();
    let path = dir.0.join("emoji.txt");
    fs::write(&path, "🦀\tかに\t\n").expect("emoji");
    let lock = lock_file(&path);
    let replacer = TextReplacer::new(|| path.clone());
    let search = |replacer: &TextReplacer| {
        replacer
            .get_search_result("かに", &[ReplacementTarget::Emoji], false)
            .len()
    };
    // 使う側は複製を持つ
    let copy = replacer.clone();
    assert_eq!(search(&copy), 0);
    drop(lock);
    // 直前に読み直して失敗したので、間を空けるまでは読まない
    assert_eq!(search(&replacer), 0);
    std::thread::sleep(std::time::Duration::from_millis(5_100));
    assert_eq!(search(&replacer), 1);
    assert_eq!(search(&copy), 1);
}

#[test]
fn unreadable_user_dictionary_folder_is_not_taken_as_empty() {
    let dir = small_dictionary();
    let store = DicdataStore::new(&dir.0, false);
    let mut state = store.prepare_state();
    // Windows では名前に使えない文字があると、有無を調べること自体が失敗する
    state.update_user_dictionary_url(&dir.0.join("a|b"), false);
    assert!(!state.can_share_static_conversion_results());
}

#[test]
fn character_table_and_meaning_table_are_read_again_later() {
    let dir = small_dictionary();
    let values = vec![1.5_f32; 502 * 502];
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_ne_bytes()).collect();
    fs::write(dir.0.join("mm.binary"), bytes).expect("mm");
    let locks = [
        lock_file(&dir.0.join("louds/charID.chid")),
        lock_file(&dir.0.join("mm.binary")),
    ];
    let mut converter = KanaKanjiConverter::with_dictionary_url(&dir.0, false);
    assert!(!found(&request(&mut converter, &dir.0)));
    drop(locks);
    // 直前に読み直して失敗したので、間を空けるまでは読まない
    assert!(!found(&request(&mut converter, &dir.0)));
    std::thread::sleep(std::time::Duration::from_millis(5_100));
    assert!(found(&request(&mut converter, &dir.0)));
    let store = &converter.converter.dicdata_store;
    assert_eq!(store.get_mm_value(1, 1), 1.5);
    let ga = Character::new("ガ").expect("ga");
    assert_eq!(store.character2char_id(&ga), 1);
    assert_eq!(
        converter
            .dicdata_store_state
            .learning_memory_manager
            .char2_u8
            .get(&ga),
        Some(&1)
    );
}

/// 1 回の変換の間は、読めなかったファイルを開き直さない。失敗はその度に数える
#[test]
fn a_failed_file_is_not_opened_again_during_one_conversion() {
    let dir = small_dictionary();
    let cc = add_cc_line(&dir.0);
    let mut store = DicdataStore::new(&dir.0, false);
    let noun = CIDData::一般名詞.cid();
    let conversion = crate::file_system::ConversionReads::begin();
    let lock = lock_file(&cc);
    assert_eq!(store.get_cc_value(noun, 5), -25.0);
    drop(lock);
    let failures = crate::file_system::read_failures();
    assert_eq!(store.get_cc_value(noun, 5), -25.0);
    assert_ne!(failures, crate::file_system::read_failures());
    drop(conversion);
    assert_eq!(store.get_cc_value(noun, 5), -3.0);
}

#[test]
fn scoring_is_read_again_later() {
    scoring_is_read_again_after(lock_file);
}

/// 開けても中身を読めない（範囲ロック）ときも同じ
#[test]
fn scoring_with_a_range_locked_table_is_read_again_later() {
    scoring_is_read_again_after(|path| {
        let file = fs::File::open(path).expect("open");
        file.lock().expect("range lock");
        file
    });
}

fn scoring_is_read_again_after(lock: impl FnOnce(&Path) -> fs::File) {
    let dir = small_dictionary();
    let tables = [
        ScoreTable::build(&[]),
        ScoreTable::build(&[]),
        ScoreTable::build(&[]),
    ];
    let affinity = dir.0.join("affinity.bin");
    fs::write(&affinity, tables_to_bytes(&tables)).expect("affinity");
    fs::write(
        dir.0.join("scoring.json"),
        r#"{"format":3,"threshold":-20,"eos":true,"learned":1,
"affinity":{"content":1,"content_cap":1,"neighbor":1,"far":1,"far_cap":1}}"#,
    )
    .expect("scoring");
    let lock = lock(&affinity);
    let mut converter = KanaKanjiConverter::with_dictionary_url(&dir.0, false);
    assert!(!converter.converter.dicdata_store.eos);
    drop(lock);
    request(&mut converter, &dir.0);
    assert!(converter.converter.dicdata_store.eos);
    assert!(
        converter
            .dicdata_store_state
            .learning_memory_manager
            .counts_once
    );
}
