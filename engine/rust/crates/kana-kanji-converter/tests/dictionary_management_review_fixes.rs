//! 独立審査の指摘を固定するテスト。
//!
//! 1. 日付を表せない時計、読めないファイル、壊れた行で、学習や語を失わず panic しない。
//! 2. `get_mm_value` は、合成した添字 `former * midCount + latter` だけを範囲検査する。
//! 3. `moving_toward_prefix_search` が返す識別子は、最初に入れた元の文字列のまま。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。同梱データ・一時フォルダーの操作で、失敗したらテストが失敗してよい"
)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kana_kanji_converter::dictionary_management::data_structure::DictionaryBuilder;
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::dictionary_management::learning_memory::{
    LearningConfig, LearningManager, LongTermLearningMemory, TemporalLearningMemoryTrie,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::dictionary_management::typo_correction::ProcessRange;
use kana_kanji_converter::input_management::{ComposingText, InputStyle};
use swift_utils::{Character, characters};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// 一時フォルダー（Drop で消す）。
struct TmpDir(PathBuf);

impl TmpDir {
    fn new(name: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("{name}-{}-{n}", std::process::id()));
        fs::create_dir_all(&path).expect("create tmp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn resource_url() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Tests/KanaKanjiConverterModuleTests/DictionaryMock")
}

fn config(memory_url: &Path) -> LearningConfig {
    LearningConfig {
        learning_type: LearningType::InputAndOutput,
        max_memory_count: 32,
        memory_url: Some(memory_url.to_path_buf()),
    }
}

/// 2021-12-01 00:00:00 UTC（日付を表せる 2022-01-08 UTC より前）の時計で作る。
fn manager_in_2021() -> LearningManager {
    manager_at(1_638_316_800.0)
}

fn manager_at(seconds: f64) -> LearningManager {
    LearningManager::with_clock(&resource_url(), Arc::new(move || seconds))
}

/// 正しい時計で「テスト」を覚えて保存する。
fn save_one_word(memory_url: &Path) {
    let mut manager = manager_at(1_735_689_600.0);
    let _ = manager.update_config(config(memory_url));
    manager.update(&[noun("テスト", "テスト")]);
    assert!(manager.save().expect("save"));
}

/// 日付と回数の書いてあるファイル
fn metadata_of(memory_url: &Path) -> Vec<u8> {
    fs::read(memory_url.join("memory.memorymetadata")).expect("metadata")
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

/// 日付を表せない時計（2022-01-08 より前、2149-06-07 以降）では、何も覚えない（ADR-060）。
#[test]
fn test_update_with_an_unrepresentable_date_learns_nothing() {
    for seconds in [1_638_316_800.0, 5_680_000_000.0, f64::NAN] {
        let dir = TmpDir::new("ReviewFixToday");
        save_one_word(dir.path());
        let before = metadata_of(dir.path());
        let mut manager = manager_at(seconds);
        let _ = manager.update_config(config(dir.path()));
        manager.update(&[noun("テスター", "テスター")]);
        manager.update(&[noun("テスト", "テスト")]);
        assert!(!manager.save().expect("save"), "{seconds}");
        assert_eq!(metadata_of(dir.path()), before, "{seconds}");
    }
}

/// 日付を表せない時計でも、忘却と中断した保存の復旧は動き、残る語の日付と回数は変わらない。
#[test]
fn test_forget_and_recovery_work_with_an_unrepresentable_date() {
    let dir = TmpDir::new("ReviewFixToday");
    save_one_word(dir.path());
    let before = metadata_of(dir.path());
    // 保存の後も残る `.2` に `.pause` が加わると、更新が途中で終わった状態になる
    fs::write(dir.path().join(".pause"), []).expect("create pause file");

    let mut manager = manager_in_2021();
    let _ = manager.update_config(config(dir.path()));
    assert!(!LongTermLearningMemory::memory_collapsed(dir.path()));
    manager
        .forget_memory(&[noun("無い語", "ナイゴ")])
        .expect("forget");
    assert_eq!(metadata_of(dir.path()), before);
}

#[test]
fn test_forget_with_unrecoverable_pause_fails_before_reading_today() {
    let dir = TmpDir::new("ReviewFixToday");
    // `.pause` があり、復旧に要る `memory.loudschars2.2` が無い。
    fs::write(dir.path().join(".pause"), []).expect("create pause file");
    let mut manager = manager_in_2021();
    // 自動の merge は復旧に失敗して諦める（「今日」には届かない）。
    let _ = manager.update_config(config(dir.path()));
    assert!(LongTermLearningMemory::memory_collapsed(dir.path()));

    assert!(manager.forget_memory(&[noun("テスト", "テスト")]).is_err());
    // 元と同じくエラーで抜け、壊れ状態のまま。
    assert!(LongTermLearningMemory::memory_collapsed(dir.path()));
}

#[test]
fn test_get_mm_value_checks_only_the_combined_index() {
    let store = DicdataStore::new(&resource_url(), false);
    // mmValue[1 * 502 + (-1)] = mmValue[501]
    assert_eq!(store.get_mm_value(1, -1), store.get_mm_value(0, 501));
}

/// 先読みした LOUDS は、後でファイルが無くなっても引ける（読み直さない）。
#[test]
fn test_preloaded_louds_is_not_read_again() {
    let dir = TmpDir::new("ReviewFixPreload");
    let louds_dir = dir.path().join("louds");
    fs::create_dir_all(&louds_dir).expect("create louds dir");
    let char2_u8 = HashMap::from([(Character::new("ガ").expect("ga"), 1)]);
    DictionaryBuilder::export_dictionary(
        &[noun("蛾", "ガ")],
        &louds_dir,
        "",
        true,
        &char2_u8,
        None,
    )
    .expect("export");

    let mut store = DicdataStore::new(dir.path(), true);
    let mut state = store.prepare_state();
    fs::remove_dir_all(&louds_dir).expect("remove louds");
    assert!(store.load_louds("ガ", &mut state).is_some());
}

#[test]
fn test_prefix_search_returns_original_first_key() {
    let dir = TmpDir::new("ReviewFixKey");
    // 標準辞書の代わりに、NFC の「ガ」の LOUDS だけを置く。
    let louds_dir = dir.path().join("louds");
    fs::create_dir_all(&louds_dir).expect("create louds dir");
    let ga = DicdataElement::new(
        "蛾",
        "ガ",
        10,
        10,
        1,
        -10.0,
        0.0,
        DicdataElementMetadata::EMPTY,
    );
    let mut char2_u8: HashMap<Character, u8> = HashMap::new();
    for (index, character) in characters("ガ").into_iter().enumerate() {
        char2_u8.insert(character, u8::try_from(index + 1).expect("small"));
    }
    DictionaryBuilder::export_dictionary(&[ga], &louds_dir, "", true, &char2_u8, None)
        .expect("export");

    let mut store = DicdataStore::new(dir.path(), false);
    let mut state = store.prepare_state();
    // NFC の「ガ」でキャッシュしておく（preload はしない）。
    assert!(store.load_louds("ガ", &mut state).is_some());

    // 先頭が `カ` + 結合濁点（分解形）の入力。
    let decomposed = "カ\u{3099}";
    let mut composing = ComposingText::new(0, Vec::new(), String::new());
    composing.insert_str_at_cursor_position(decomposed, &InputStyle::Direct);
    let result = store.moving_toward_prefix_search(
        &composing,
        None,
        Some(ProcessRange {
            left_index: 0,
            right_index_range: 0..1,
        }),
        false,
        false,
        &mut state,
    );
    let keys: Vec<&str> = result.indices.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, vec![decomposed]);
}

/// ほかのプロセスが掴んでいるのと同じ状態にする（共有を一切許さずに開く）
#[cfg(windows)]
fn lock_file(path: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .expect("lock")
}

/// フォルダーの中の、拡張子が `extension` のファイルを全部掴む
#[cfg(windows)]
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

/// `ガ`・`ク` だけの文字表と、標準の辞書（`words`）を持つ辞書のフォルダー
fn small_dictionary(dir: &Path, words: &[DicdataElement]) -> HashMap<Character, u8> {
    let louds_dir = dir.join("louds");
    fs::create_dir_all(&louds_dir).expect("create louds dir");
    fs::write(louds_dir.join("charID.chid"), "\0ガク").expect("chid");
    let char2_u8 = DictionaryBuilder::char_id_map("\0ガク");
    DictionaryBuilder::export_dictionary(words, &louds_dir, "", true, &char2_u8, None)
        .expect("export");
    char2_u8
}

/// 掴まれていて読めなかった辞書は「無い」と覚えず、離されたら引ける。
#[cfg(windows)]
#[test]
fn test_unreadable_louds_is_read_again() {
    let dir = TmpDir::new("ReviewFixLocked");
    small_dictionary(dir.path(), &[noun("蛾", "ガ")]);
    let store = DicdataStore::new(dir.path(), false);
    let user_dir = dir.path().join("user");
    let memory_dir = dir.path().join("memory");
    fs::create_dir_all(&user_dir).expect("user dir");
    fs::create_dir_all(&memory_dir).expect("memory dir");
    store
        .export_user_dictionary(&[noun("我", "ガ")], &[noun("画", "ガ")], &user_dir)
        .expect("export user");
    let mut manager = LearningManager::with_clock(dir.path(), Arc::new(|| 1_735_689_600.0));
    let _ = manager.update_config(config(&memory_dir));
    manager.update(&[noun("賀", "ガ")]);
    assert!(manager.save().expect("save"));

    let id = store.character2char_id(&Character::new("ガ").expect("ga"));
    for (query, directory, extension) in [
        ("user", user_dir.clone(), "louds"),
        ("user_shortcuts", user_dir.clone(), "louds"),
        ("memory", memory_dir.clone(), "louds"),
        ("memory", memory_dir.clone(), "loudschars2"),
        ("ガ", dir.path().join("louds"), "louds"),
    ] {
        let mut state = store.prepare_state();
        state.update_user_dictionary_url(&user_dir, false);
        state.update_learning_config(config(&memory_dir));
        let mut store = DicdataStore::new(dir.path(), false);
        let locks = lock_all(&directory, extension);
        assert!(
            store
                .perfect_matching_search(query, &[id], &mut state)
                .is_empty(),
            "{query} {extension}"
        );
        drop(locks);
        assert!(
            !store
                .perfect_matching_search(query, &[id], &mut state)
                .is_empty(),
            "{query} {extension}"
        );
    }
}

/// 標準の辞書を読めなかったときの空の予測は覚えない。
#[cfg(windows)]
#[test]
fn test_unreadable_dictionary_does_not_cache_empty_predictions() {
    let dir = TmpDir::new("ReviewFixPrediction");
    small_dictionary(dir.path(), &[noun("学", "ガク")]);
    for extension in ["louds", "loudstxt3"] {
        let mut store = DicdataStore::new(dir.path(), false);
        let mut state = store.prepare_state();
        let locks = lock_all(&dir.path().join("louds"), extension);
        assert!(
            store
                .get_word_predictions("ガ", &mut state, false, 10)
                .is_empty()
        );
        drop(locks);
        let words = store.get_word_predictions("ガ", &mut state, false, 10);
        assert_eq!(
            words.first().map(|(_, word)| word.word.as_str()),
            Some("学"),
            "{extension}"
        );
    }
}

/// 掴まれていて読めなかった品詞の連接は、離されたら読む。
#[cfg(windows)]
#[test]
fn test_unreadable_cc_line_is_read_again() {
    let dir = TmpDir::new("ReviewFixCc");
    fs::create_dir_all(dir.path().join("cb")).expect("cb");
    let mut line = (-1_i32).to_ne_bytes().to_vec();
    line.extend((-3.0_f32).to_ne_bytes());
    let path = dir.path().join("cb/10.binary");
    fs::write(&path, line).expect("write");

    let mut store = DicdataStore::new(dir.path(), false);
    let lock = lock_file(&path);
    assert_eq!(store.get_cc_value(10, 5), -25.0);
    drop(lock);
    assert_eq!(store.get_cc_value(10, 5), -3.0);
}

/// 起動時に 1 回だけ読むファイルは、少しの間掴まれていても読み直して読む。
#[cfg(windows)]
#[test]
fn test_startup_files_are_read_again_while_locked() {
    let dir = TmpDir::new("ReviewFixStartup");
    small_dictionary(dir.path(), &[noun("蛾", "ガ")]);
    let ga = Character::new("ガ").expect("ga");
    let lock = lock_file(&dir.path().join("louds/charID.chid"));
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(50));
        drop(lock);
    });
    let store = DicdataStore::new(dir.path(), false);
    release.join().expect("join");
    assert_eq!(store.character2char_id(&ga), 1);
}

/// 範囲外の品詞・意味の ID を持つ学習・ユーザー辞書の行は捨てる（点を引くときに panic しない）。
#[test]
fn test_rows_with_out_of_range_ids_are_dropped() {
    let dir = TmpDir::new("ReviewFixIds");
    let char2_u8 = small_dictionary(dir.path(), &[]);
    let user_dir = dir.path().join("user");
    let memory_dir = dir.path().join("memory");
    fs::create_dir_all(&user_dir).expect("user dir");
    fs::create_dir_all(&memory_dir).expect("memory dir");
    let row = |word: &str, lcid: i64, rcid: i64, mid: i64| {
        DicdataElement::new(
            word,
            "ガ",
            lcid,
            rcid,
            mid,
            -10.0,
            0.0,
            DicdataElementMetadata::EMPTY,
        )
    };
    let rows = [
        row("正", 10, 10, 1),
        row("左", 60_000, 10, 1),
        row("右", 10, 60_000, 1),
        row("意", 10, 10, 600),
    ];
    let mut store = DicdataStore::new(dir.path(), false);
    store
        .export_user_dictionary(&rows, &rows, &user_dir)
        .expect("export user");
    let id = *char2_u8
        .get(&Character::new("ガ").expect("ga"))
        .expect("id");
    let mut trie = TemporalLearningMemoryTrie::new();
    for row in &rows {
        trie.memorize(row, &[id], 1000);
    }
    LongTermLearningMemory::update(&trie, &memory_dir).expect("update");

    let mut state = store.prepare_state();
    state.update_user_dictionary_url(&user_dir, false);
    state.update_learning_config(config(&memory_dir));
    for query in ["user", "user_shortcuts", "memory"] {
        let indices = store.perfect_matching_search(query, &[id], &mut state);
        let words: Vec<String> = store
            .get_dicdata_from_loudstxt3(query, &indices, &state)
            .into_iter()
            .map(|element| element.word)
            .collect();
        assert_eq!(words, vec!["正"], "{query}");
    }
}

/// ユーザー辞書・学習の LOUDS があるときは、同じ名前の標準の辞書のシャードを混ぜない。
#[test]
fn test_standard_shards_with_the_same_name_are_not_mixed_in() {
    let dir = TmpDir::new("ReviewFixShadow");
    let char2_u8 = small_dictionary(dir.path(), &[]);
    let id = *char2_u8
        .get(&Character::new("ガ").expect("ga"))
        .expect("id");
    let user_dir = dir.path().join("user");
    let memory_dir = dir.path().join("memory");
    fs::create_dir_all(&user_dir).expect("user dir");
    fs::create_dir_all(&memory_dir).expect("memory dir");
    let store = DicdataStore::new(dir.path(), false);
    // 標準の辞書の側に、同じ名前のシャードを置く
    let standard = dir.path().join("louds");
    let other = [noun("標準", "ガ")];
    store
        .export_user_dictionary(&other, &other, &standard)
        .expect("export standard");
    let mut trie = TemporalLearningMemoryTrie::new();
    trie.memorize(&other[0], &[id], 1000);
    LongTermLearningMemory::update(&trie, &standard).expect("standard memory");

    store
        .export_user_dictionary(&[noun("我", "ガ")], &[noun("我", "ガ")], &user_dir)
        .expect("export user");
    let mut trie = TemporalLearningMemoryTrie::new();
    trie.memorize(&noun("我", "ガ"), &[id], 1000);
    LongTermLearningMemory::update(&trie, &memory_dir).expect("update");

    for preload in [false, true] {
        let mut store = DicdataStore::new(dir.path(), preload);
        let mut state = store.prepare_state();
        state.update_user_dictionary_url(&user_dir, false);
        state.update_learning_config(config(&memory_dir));
        for query in ["user", "user_shortcuts", "memory"] {
            let indices = store.perfect_matching_search(query, &[id], &mut state);
            let words: Vec<String> = store
                .get_dicdata_from_loudstxt3(query, &indices, &state)
                .into_iter()
                .map(|element| element.word)
                .collect();
            assert_eq!(words, vec!["我"], "{query} preload={preload}");
        }
    }
}
