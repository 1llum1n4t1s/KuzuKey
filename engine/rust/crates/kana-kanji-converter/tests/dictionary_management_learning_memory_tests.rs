//! `Tests/KanaKanjiConverterModuleTests/DictionaryManagement/LearningMemoryTests.swift` の移植（8 件）。期待値は元のまま。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。同梱データ・一時フォルダーの操作で、失敗したらテストが失敗してよい"
)]

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kana_kanji_converter::converter_api::Candidate;
use kana_kanji_converter::dictionary_management::data_structure::{DictionaryBuilder, Louds};
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::dictionary_management::learning_memory::{
    LearningConfig, LearningManager, LongTermLearningMemory, TemporalLearningMemoryTrie,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::{ComposingCount, ComposingText, InputStyle};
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

fn get_config_for_memory_test(memory_url: &Path) -> LearningConfig {
    LearningConfig {
        learning_type: LearningType::InputAndOutput,
        max_memory_count: 32,
        memory_url: Some(memory_url.to_path_buf()),
    }
}

fn element(word: &str, ruby: &str, cid: CIDData, value: f32) -> DicdataElement {
    DicdataElement::with_cid(
        word,
        ruby,
        cid.cid(),
        MIDData::一般.mid(),
        value,
        0.0,
        DicdataElementMetadata::EMPTY,
    )
}

fn parse_all(binary: &[u8]) -> Vec<DicdataElement> {
    let count = Louds::loudstxt3_entry_count(binary).expect("entry count");
    let indices: Vec<i64> = (0..count as i64).collect();
    Louds::parse_loudstxt3_binary(binary, &indices)
}

#[test]
fn test_tabs_are_not_learned_as_words_or_combined_entries() {
    let dir = TmpDir::new("LearningMemoryTabs");
    let mut manager = LearningManager::new(&resource_url());
    let _ = manager.update_config(get_config_for_memory_test(dir.path()));
    manager
        .char2_u8
        .insert(Character::new("\t").expect("tab"), 255);
    let valid = element("テスト", "テスト", CIDData::一般名詞, -10.0);
    let invalid_word = element("テ\tスト", "テスト", CIDData::一般名詞, -10.0);
    let invalid_ruby = element("テスト", "テ\tスト", CIDData::一般名詞, -10.0);
    manager.update(std::slice::from_ref(&invalid_word));
    manager.update(std::slice::from_ref(&invalid_ruby));
    assert!(!manager.save().expect("save"));

    manager.update(&[valid.clone(), invalid_word, valid.clone()]);
    assert!(manager.save().expect("save"));
    manager.update(std::slice::from_ref(&valid));
    assert!(manager.save().expect("save"));
    let data = fs::read(dir.path().join("memory0.loudstxt3")).expect("read");
    let parsed = parse_all(&data);
    assert_eq!(
        parsed.iter().map(|d| d.word.clone()).collect::<Vec<_>>(),
        vec![valid.word.clone()]
    );
    assert_eq!(
        parsed.iter().map(|d| d.ruby.clone()).collect::<Vec<_>>(),
        vec![valid.ruby.clone()]
    );
}

#[test]
fn test_save_keeps_later_shards_when_earlier_shard_is_missing() {
    let dir = TmpDir::new("LearningMemoryShards");
    let mut manager = LearningManager::new(&resource_url());
    let _ = manager.update_config(get_config_for_memory_test(dir.path()));
    let long_ruby = "テ".repeat(DictionaryBuilder::ENTRIES_PER_SHARD);
    let old = element("長い読み", &long_ruby, CIDData::一般名詞, -10.0);
    let lost = element("消える語", "テスト", CIDData::一般名詞, -11.0);
    manager.update(std::slice::from_ref(&old));
    manager.update(std::slice::from_ref(&lost));
    assert!(manager.save().expect("save"));
    assert!(dir.path().join("memory1.loudstxt3").exists());
    fs::remove_file(dir.path().join("memory0.loudstxt3")).expect("remove");

    let new = element("テスター", "テスター", CIDData::一般名詞, -12.0);
    manager.update(std::slice::from_ref(&new));
    assert!(manager.save().expect("save"));
    let mut parsed: Vec<DicdataElement> = Vec::new();
    for shard in 0..=1 {
        let data = fs::read(dir.path().join(format!("memory{shard}.loudstxt3"))).expect("read");
        parsed.extend(parse_all(&data));
    }
    let words: HashSet<String> = parsed.iter().map(|d| d.word.clone()).collect();
    let expected: HashSet<String> = [old.word.clone(), new.word.clone()].into_iter().collect();
    assert_eq!(words, expected);
}

#[test]
fn test_save_discards_corrupt_stored_entries() {
    for corruption in [
        "extra-tab",
        "truncated-rows",
        "invalid-offset",
        "truncated-header",
    ] {
        let dir = TmpDir::new("LearningMemoryCorrupt");
        let mut manager = LearningManager::new(&resource_url());
        let _ = manager.update_config(get_config_for_memory_test(dir.path()));
        let old = element("テスト", "テスト", CIDData::一般名詞, -10.0);
        manager.update(std::slice::from_ref(&old));
        assert!(manager.save().expect("save"));
        let url = dir.path().join("memory0.loudstxt3");
        let mut data = fs::read(&url).expect("read");
        let count = Louds::loudstxt3_entry_count(&data).expect("entry count");
        let last_offset_position = 2 + (count - 1) * 4;
        let last_offset: usize = (0..4).fold(0, |acc, i| {
            acc | (usize::from(data[last_offset_position + i]) << (i * 8))
        });
        match corruption {
            "extra-tab" => data.extend("\t余分".bytes()),
            "truncated-rows" => data.truncate(last_offset + 2),
            "invalid-offset" => {
                data[last_offset_position..last_offset_position + 4].copy_from_slice(&[0, 0, 0, 0]);
            }
            _ => data = vec![1],
        }
        fs::write(&url, &data).expect("write");
        let new = element("テスター", "テスター", CIDData::一般名詞, -12.0);
        manager.update(std::slice::from_ref(&new));
        assert!(manager.save().expect("save"), "{corruption}");
        let saved = fs::read(&url).expect("read");
        let parsed = parse_all(&saved);
        assert_eq!(
            parsed.iter().map(|d| d.word.clone()).collect::<Vec<_>>(),
            vec![new.word.clone()],
            "{corruption}"
        );
        assert_eq!(
            parsed.iter().map(|d| d.ruby.clone()).collect::<Vec<_>>(),
            vec![new.ruby.clone()],
            "{corruption}"
        );
    }
}

#[test]
fn test_save_skips_when_no_pending_memory() {
    let dir = TmpDir::new("LearningMemoryTest");
    let mut manager = LearningManager::new(&resource_url());
    let _ = manager.update_config(get_config_for_memory_test(dir.path()));

    assert!(!manager.save().expect("save"));

    let element = element("テスト", "テスト", CIDData::一般名詞, -10.0);
    manager.update(&[element]);
    assert!(manager.save().expect("save"));
    assert!(!manager.save().expect("save"));
}

#[test]
fn test_pause_file_is_cleared_on_init() {
    let dir = TmpDir::new("LearningMemoryTest");
    let config = get_config_for_memory_test(dir.path());
    let mut manager = LearningManager::new(&resource_url());
    let _ = manager.update_config(config.clone());

    let element = element("テスト", "テスト", CIDData::一般名詞, -10.0);
    manager.update(&[element]);
    manager.save().expect("save");

    let pause_url = dir.path().join(".pause");
    fs::write(&pause_url, []).expect("create pause file");
    assert!(LongTermLearningMemory::memory_collapsed(dir.path()));

    let _ = manager.update_config(config);

    assert!(!LongTermLearningMemory::memory_collapsed(dir.path()));
    let _ = fs::remove_file(&pause_url);
}

#[test]
fn test_memory_files_create_and_remove() {
    let dir = TmpDir::new("LearningMemoryTest");
    let config = get_config_for_memory_test(dir.path());
    let mut manager = LearningManager::new(&resource_url());
    let _ = manager.update_config(config);

    let element = element("テスト", "テスト", CIDData::一般名詞, -10.0);
    manager.update(&[element]);
    manager.save().expect("save");

    let files: Vec<String> = fs::read_dir(dir.path())
        .expect("read dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert!(files.iter().any(|f| f == "memory.louds"));
    assert!(files.iter().any(|f| f == "memory.loudschars2"));
    assert!(files.iter().any(|f| f == "memory.memorymetadata"));
    assert!(files.iter().any(|f| f.ends_with(".loudstxt3")));

    manager.reset_memory().expect("reset");
    let files_after: Vec<_> = fs::read_dir(dir.path()).expect("read dir").collect();
    assert!(files_after.is_empty());
}

fn learned(
    store: &mut DicdataStore,
    state: &mut kana_kanji_converter::dictionary_management::dicdata_store_state::DicdataStoreState,
    char_ids: &[u8],
) -> Vec<DicdataElement> {
    let indices = store.perfect_matching_search("memory", char_ids, state);
    store.get_dicdata_from_loudstxt3("memory", &indices, state)
}

fn char_ids(store: &DicdataStore, text: &str) -> Vec<u8> {
    characters(text)
        .iter()
        .map(|c| store.character2char_id(c))
        .collect()
}

fn forget_candidate(element: &DicdataElement) -> Candidate {
    Candidate::new(
        element.word.clone(),
        element.value(),
        ComposingCount::InputCount(3),
        element.mid,
        vec![element.clone()],
        true,
        true,
    )
}

#[test]
fn test_forget_memory() {
    let dir = TmpDir::new("LearningManagerPersistence");
    let mut dicdata_store = DicdataStore::new(&resource_url(), false);

    let config = get_config_for_memory_test(dir.path());
    let mut state = dicdata_store.prepare_state();
    let _ = state.learning_memory_manager.update_config(config);
    let element = element("テスト", "テスト", CIDData::一般名詞, -10.0);
    state
        .learning_memory_manager
        .update(std::slice::from_ref(&element));
    state.learning_memory_manager.save().expect("save");

    let ids = char_ids(&dicdata_store, "テスト");
    let dicdata = learned(&mut dicdata_store, &mut state, &ids);
    assert!(!dicdata.is_empty());
    assert!(
        dicdata
            .iter()
            .any(|d| d.word == element.word && d.ruby == element.ruby)
    );

    state
        .forget_memory(&forget_candidate(&element))
        .expect("forget");
    let dicdata2 = learned(&mut dicdata_store, &mut state, &ids);
    assert!(
        !dicdata2
            .iter()
            .any(|d| d.word == element.word && d.ruby == element.ruby)
    );
}

/// 記憶のシャードを読み込み済み（キャッシュ済み）でも、保存した語が見え、忘れた語が見えなくなる。
#[test]
fn test_memory_shard_cache_is_refreshed_by_save_and_forget() {
    let dir = TmpDir::new("LearningManagerShardCache");
    let mut dicdata_store = DicdataStore::new(&resource_url(), false);

    let mut state = dicdata_store.prepare_state();
    let _ = state
        .learning_memory_manager
        .update_config(get_config_for_memory_test(dir.path()));
    let first = element("テスト", "テスト", CIDData::一般名詞, -10.0);
    state
        .learning_memory_manager
        .update(std::slice::from_ref(&first));
    state.save_memory().expect("save");

    let ids = char_ids(&dicdata_store, "テスト");
    let has = |dicdata: &[DicdataElement], target: &DicdataElement| {
        dicdata
            .iter()
            .any(|d| d.word == target.word && d.ruby == target.ruby)
    };
    assert!(has(&learned(&mut dicdata_store, &mut state, &ids), &first));

    let second = element("テスト二", "テスト", CIDData::一般名詞, -10.0);
    state
        .learning_memory_manager
        .update(std::slice::from_ref(&second));
    state.save_memory().expect("save");
    let dicdata = learned(&mut dicdata_store, &mut state, &ids);
    assert!(has(&dicdata, &first));
    assert!(has(&dicdata, &second));

    state
        .forget_memory(&forget_candidate(&second))
        .expect("forget");
    let dicdata = learned(&mut dicdata_store, &mut state, &ids);
    assert!(!has(&dicdata, &second));
}

/// 保存前の学習語は、今回足した字で終わるものも引ける（1 字ずつの入力。ADR-043）。
#[test]
fn test_unsaved_word_ending_at_the_new_character_is_looked_up() {
    let dir = TmpDir::new("LearningManagerUnsaved");
    let mut dicdata_store = DicdataStore::new(&resource_url(), false);

    let mut state = dicdata_store.prepare_state();
    let _ = state
        .learning_memory_manager
        .update_config(get_config_for_memory_test(dir.path()));
    let element = element("未保存の語", "テスト", CIDData::一般名詞, -10.0);
    state
        .learning_memory_manager
        .update(std::slice::from_ref(&element));

    let mut composing_text = ComposingText::default();
    composing_text.insert_str_at_cursor_position("てすと", &InputStyle::Direct);
    let nodes = dicdata_store.lookup_dicdata(
        &composing_text,
        None,
        Some(&(0, Some(2..3))),
        false,
        &mut state,
    );
    assert!(nodes.iter().any(|node| node.data.word == element.word));
}

/// 読みを指定した忘却は、読みの違う同じ表記を残す（`forget_memory` は両方忘れる）
#[test]
fn test_forget_memory_of_reading_keeps_other_readings() {
    for exact in [true, false] {
        let dir = TmpDir::new("LearningManagerReading");
        let mut dicdata_store = DicdataStore::new(&resource_url(), false);
        let mut state = dicdata_store.prepare_state();
        let _ = state
            .learning_memory_manager
            .update_config(get_config_for_memory_test(dir.path()));
        let kept = element("河野", "コウノ", CIDData::固有名詞, -10.0);
        let forgotten = element("河野", "カワノ", CIDData::固有名詞, -10.0);
        for word in [&kept, &forgotten] {
            state
                .learning_memory_manager
                .update(std::slice::from_ref(word));
        }
        state.learning_memory_manager.save().expect("save");
        let target = forget_candidate(&forgotten);
        if exact {
            state.forget_memory_of_reading(&target).expect("forget");
        } else {
            state.forget_memory(&target).expect("forget");
        }
        for (ruby, remains) in [("コウノ", exact), ("カワノ", false)] {
            let ids = char_ids(&dicdata_store, ruby);
            let found = learned(&mut dicdata_store, &mut state, &ids);
            assert_eq!(
                found.iter().any(|d| d.word == "河野"),
                remains,
                "{ruby} exact={exact}"
            );
        }
    }
}

#[test]
fn test_coarse_forget_memory() {
    let dir = TmpDir::new("LearningManagerPersistence");
    let mut dicdata_store = DicdataStore::new(&resource_url(), false);

    let config = get_config_for_memory_test(dir.path());
    let mut state = dicdata_store.prepare_state();
    let _ = state.learning_memory_manager.update_config(config);
    let element = element("テスト", "テスト", CIDData::一般名詞, -10.0);
    state
        .learning_memory_manager
        .update(std::slice::from_ref(&element));
    let different_cid_element = self::element("テスト", "テスト", CIDData::固有名詞, -10.0);
    state
        .learning_memory_manager
        .update(&[different_cid_element]);
    state.learning_memory_manager.save().expect("save");

    let ids = char_ids(&dicdata_store, "テスト");
    let dicdata = learned(&mut dicdata_store, &mut state, &ids);
    assert!(!dicdata.is_empty());
    assert_eq!(
        dicdata
            .iter()
            .filter(|d| d.word == element.word && d.ruby == element.ruby)
            .count(),
        2
    );

    state
        .forget_memory(&forget_candidate(&element))
        .expect("forget");

    let dicdata2 = learned(&mut dicdata_store, &mut state, &ids);
    assert!(
        !dicdata2
            .iter()
            .any(|d| d.word == element.word && d.ruby == element.ruby)
    );
}

/// `count` 語を長期記憶に書き出す（ノードが 2048 を超えるとシャードが 2 つになる）。
fn write_words(directory: &Path, count: u16) {
    let mut trie = TemporalLearningMemoryTrie::new();
    for i in 0..count {
        let chars = [(i / 200 + 1) as u8, (i % 200 + 1) as u8];
        let word = format!("語{i}");
        trie.memorize(
            &element(&word, &word, CIDData::一般名詞, -10.0),
            &chars,
            1000,
        );
    }
    LongTermLearningMemory::update(&trie, directory).expect("update");
}

fn file_names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// 2 シャード分を書いてから減らし、名前が似ているだけのファイルを置く。
fn shrunk(name: &str) -> TmpDir {
    let dir = TmpDir::new(name);
    write_words(dir.path(), 3000);
    write_words(dir.path(), 10);
    for name in [
        "memory01.loudstxt3",
        "memory1.loudstxt3.bak",
        "memoryX.loudstxt3",
        "user1.loudstxt3",
    ] {
        fs::write(dir.path().join(name), []).expect("write");
    }
    dir
}

#[test]
fn test_remove_stale_shards_after_shrinking() {
    let dir = shrunk("LearningMemoryShrink");
    let mut expected = file_names(dir.path());
    assert!(expected.iter().any(|name| name == "memory1.loudstxt3"));
    assert!(expected.iter().any(|name| name == "memory1.loudstxt3.2"));
    expected.retain(|name| name != "memory1.loudstxt3" && name != "memory1.loudstxt3.2");

    LongTermLearningMemory::remove_stale_shards(dir.path()).expect("remove");

    assert_eq!(file_names(dir.path()), expected);
    let louds = Louds::load_memory(dir.path()).expect("louds");
    let index = louds.search_node_index(&[1, 6]).expect("node");
    let words = Louds::get_memory_data_for_loudstxt3(
        "memory0",
        &[i64::try_from(index).expect("index")],
        None,
        dir.path(),
    );
    assert_eq!(words.first().map(|word| word.word.as_str()), Some("語5"));
}

/// 書き出しの途中で止まると残る一時ファイルと、名前が似ているだけのファイルを置く。
fn leave_temporaries(dir: &Path) -> [&'static str; 3] {
    for name in [
        "memory0.loudstxt3.2.123.4.tmp",
        "memory.louds.2.123.5.tmp",
        "memory.memorymetadata.123.6.tmp",
    ] {
        fs::write(dir.join(name), []).expect("write");
    }
    let unrelated = [
        "memory0.loudstxt3.2.tmp",
        "memory.txt.123.4.tmp",
        "user.louds.1.2.tmp",
    ];
    for name in unrelated {
        fs::write(dir.join(name), []).expect("write");
    }
    unrelated
}

/// 使用中で消せない一時ファイルがあっても、余りのシャードは消す
#[cfg(windows)]
#[test]
fn test_stale_shards_are_removed_when_a_temporary_is_in_use() {
    use std::os::windows::fs::OpenOptionsExt;

    let dir = shrunk("LearningMemoryBusyTemporary");
    leave_temporaries(dir.path());
    let temporary = dir.path().join("memory0.loudstxt3.2.123.4.tmp");
    let busy = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&temporary)
        .expect("open");
    assert!(LongTermLearningMemory::remove_stale_shards(dir.path()).is_err());
    drop(busy);
    let left = file_names(dir.path());
    assert!(temporary.exists());
    assert!(!left.iter().any(|name| name == "memory1.loudstxt3"));
}

#[test]
fn test_leftover_temporaries_are_removed() {
    let dir = TmpDir::new("LearningMemoryTemporaries");
    write_words(dir.path(), 10);
    let mut expected = file_names(dir.path());
    let unrelated = leave_temporaries(dir.path());
    expected.extend(unrelated.map(Into::into));
    expected.sort();

    let pause = dir.path().join(".pause");
    fs::write(&pause, []).expect("write");
    let before = file_names(dir.path());
    LongTermLearningMemory::remove_stale_shards(dir.path()).expect("remove");
    assert_eq!(file_names(dir.path()), before);
    fs::remove_file(&pause).expect("remove");

    LongTermLearningMemory::remove_stale_shards(dir.path()).expect("remove");
    let mut left = file_names(dir.path());
    left.sort();
    assert_eq!(left, expected);

    leave_temporaries(dir.path());
    LongTermLearningMemory::reset(dir.path()).expect("reset");
    let mut left = file_names(dir.path());
    left.sort();
    let mut unrelated = unrelated.to_vec();
    unrelated.sort_unstable();
    assert_eq!(left, unrelated);
}

#[test]
fn test_remove_stale_shards_keeps_files_in_use() {
    let dir = TmpDir::new("LearningMemoryKeep");
    write_words(dir.path(), 3000);
    let before = file_names(dir.path());

    LongTermLearningMemory::remove_stale_shards(dir.path()).expect("remove");

    assert_eq!(file_names(dir.path()), before);
}

#[test]
fn test_remove_stale_shards_does_nothing_while_paused() {
    let dir = shrunk("LearningMemoryPaused");
    fs::write(dir.path().join(".pause"), []).expect("write");
    let before = file_names(dir.path());

    LongTermLearningMemory::remove_stale_shards(dir.path()).expect("remove");

    assert_eq!(file_names(dir.path()), before);
}

#[test]
fn test_remove_stale_shards_does_nothing_when_counts_do_not_match() {
    let dir = shrunk("LearningMemoryMismatch");
    fs::copy(
        dir.path().join("memory1.loudstxt3"),
        dir.path().join("memory0.loudstxt3"),
    )
    .expect("copy");
    let before = file_names(dir.path());

    LongTermLearningMemory::remove_stale_shards(dir.path()).expect("remove");

    assert_eq!(file_names(dir.path()), before);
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

#[cfg(windows)]
#[test]
fn test_save_fails_instead_of_dropping_unreadable_memory() {
    for locked in ["memory.memorymetadata", "memory0.loudstxt3"] {
        let dir = TmpDir::new("LearningMemoryLocked");
        let mut manager = LearningManager::new(&resource_url());
        let _ = manager.update_config(get_config_for_memory_test(dir.path()));
        let old = element("テスト", "テスト", CIDData::一般名詞, -10.0);
        manager.update(std::slice::from_ref(&old));
        assert!(manager.save().expect("save"));

        let new = element("テスター", "テスター", CIDData::一般名詞, -12.0);
        manager.update(std::slice::from_ref(&new));
        let lock = lock_file(&dir.path().join(locked));
        assert!(manager.save().is_err(), "{locked}");
        drop(lock);

        assert!(manager.save().expect("save"), "{locked}");
        let data = fs::read(dir.path().join("memory0.loudstxt3")).expect("read");
        let words: HashSet<String> = parse_all(&data).into_iter().map(|d| d.word).collect();
        let expected: HashSet<String> = [old.word, new.word].into_iter().collect();
        assert_eq!(words, expected, "{locked}");
    }
}

#[cfg(windows)]
#[test]
fn test_reset_removes_the_rest_when_one_file_is_locked() {
    let dir = TmpDir::new("LearningMemoryReset");
    let first = dir.path().join("memory.louds");
    let second = dir.path().join("memory0.loudstxt3");
    fs::write(&first, []).expect("write");
    fs::write(&second, []).expect("write");
    let lock = lock_file(&first);
    assert!(LongTermLearningMemory::reset(dir.path()).is_err());
    assert!(!second.exists());
    drop(lock);
}

#[test]
fn test_forget_without_character_table_keeps_memory_files() {
    let dir = TmpDir::new("LearningMemoryNoCharTable");
    let mut manager = LearningManager::new(&resource_url());
    let _ = manager.update_config(get_config_for_memory_test(dir.path()));
    let old = element("テスト", "テスト", CIDData::一般名詞, -10.0);
    manager.update(std::slice::from_ref(&old));
    assert!(manager.save().expect("save"));
    let files = || {
        ["memory.memorymetadata", "memory0.loudstxt3", "memory.louds"]
            .map(|name| fs::read(dir.path().join(name)).expect("read"))
    };
    let before = files();

    manager.char2_u8.clear();
    assert!(manager.forget_memory(std::slice::from_ref(&old)).is_err());
    assert_eq!(files(), before);
}

#[cfg(windows)]
#[test]
fn test_reset_keeps_everything_when_the_pause_file_is_locked() {
    let dir = TmpDir::new("LearningMemoryPauseLeft");
    let mut manager = LearningManager::new(&resource_url());
    let _ = manager.update_config(get_config_for_memory_test(dir.path()));
    let old = element("テスト", "テスト", CIDData::一般名詞, -10.0);
    manager.update(std::slice::from_ref(&old));
    assert!(manager.save().expect("save"));
    let pause = dir.path().join(".pause");
    fs::write(&pause, []).expect("write");
    let lock = lock_file(&pause);
    assert!(manager.reset_memory().is_err());
    drop(lock);

    let new = element("テスター", "テスター", CIDData::一般名詞, -12.0);
    manager.update(std::slice::from_ref(&new));
    assert!(manager.save().expect("save"));
    assert!(!pause.exists());
    let data = fs::read(dir.path().join("memory0.loudstxt3")).expect("read");
    let mut words: Vec<String> = parse_all(&data).into_iter().map(|d| d.word).collect();
    words.sort();
    let mut expected = vec![old.word, new.word];
    expected.sort();
    assert_eq!(words, expected);
    manager.reset_memory().expect("reset");
    let left: Vec<_> = fs::read_dir(dir.path())
        .expect("read_dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[cfg(windows)]
#[test]
fn test_interrupted_save_is_counted_once_after_recovery() {
    let files = |interrupted: bool| {
        let dir = TmpDir::new("LearningMemoryInterrupted");
        let mut manager = LearningManager::new(&resource_url());
        let _ = manager.update_config(get_config_for_memory_test(dir.path()));
        let word = element("テスト", "テスト", CIDData::一般名詞, -10.0);
        manager.update(std::slice::from_ref(&word));
        assert!(manager.save().expect("save"));
        manager.update(std::slice::from_ref(&word));
        if interrupted {
            let lock = lock_file(&dir.path().join("memory.louds"));
            assert!(manager.save().is_err());
            drop(lock);
        }
        assert!(manager.save().expect("save"));
        assert!(!dir.path().join(".pause").exists());
        ["memory.memorymetadata", "memory0.loudstxt3"]
            .map(|name| fs::read(dir.path().join(name)).expect("read"))
    };
    assert_eq!(files(true), files(false));
}

#[test]
fn test_reset_after_an_interrupted_save_enables_learning_again() {
    let dir = TmpDir::new("LearningMemoryResetPaused");
    fs::write(dir.path().join("memory.louds"), []).expect("write");
    fs::write(dir.path().join(".pause"), []).expect("write");
    let mut manager = LearningManager::new(&resource_url());
    let _ = manager.update_config(get_config_for_memory_test(dir.path()));
    assert!(!manager.enabled());
    manager.reset_memory().expect("reset");
    assert!(manager.enabled());
}

/// `seconds`（1970-01-01 UTC から）を指す、動かせる時計の学習
fn manager_with_clock(seconds: &Arc<AtomicUsize>, memory_url: &Path) -> LearningManager {
    let seconds = Arc::clone(seconds);
    let mut manager = LearningManager::with_clock(
        &resource_url(),
        Arc::new(move || seconds.load(Ordering::SeqCst) as f64),
    );
    let _ = manager.update_config(get_config_for_memory_test(memory_url));
    manager
}

fn stored_words(directory: &Path) -> Vec<(String, f32)> {
    let data = fs::read(directory.join("memory0.loudstxt3")).expect("read");
    parse_all(&data)
        .into_iter()
        .map(|element| (element.word.clone(), element.value()))
        .collect()
}

/// 時計が過去へ戻っている間に保存しても、戻った後に前の学習の回数は変わらず消えない（ADR-059）。
#[test]
fn test_clock_going_backwards_keeps_learned_words() {
    const DAY: usize = 86_400;
    const NOW: usize = 1_735_689_600;
    for days_back in [200, 10] {
        let dir = TmpDir::new("LearningMemoryClock");
        let seconds = Arc::new(AtomicUsize::new(NOW));
        let mut manager = manager_with_clock(&seconds, dir.path());
        let old = element("テスト", "テスト", CIDData::一般名詞, -10.0);
        for _ in 0..2 {
            manager.update(std::slice::from_ref(&old));
            assert!(manager.save().expect("save"));
        }
        let before = stored_words(dir.path());

        seconds.store(NOW - days_back * DAY, Ordering::SeqCst);
        manager.update(&[element("テスター", "テスター", CIDData::一般名詞, -12.0)]);
        assert!(manager.save().expect("save"));
        seconds.store(NOW, Ordering::SeqCst);
        manager.update(&[element("テス", "テス", CIDData::一般名詞, -12.0)]);
        assert!(manager.save().expect("save"));

        let after = stored_words(dir.path());
        assert!(
            before.iter().all(|word| after.contains(word)),
            "{days_back}: {after:?}"
        );
    }
}

/// 同じ読みの語が 256 以上でも保存でき、最近使った 255 語が残る。
#[test]
fn test_save_keeps_the_most_recent_words_of_one_reading() {
    let dir = TmpDir::new("LearningMemoryManyWords");
    let seconds = Arc::new(AtomicUsize::new(1_735_689_600));
    let mut manager = manager_with_clock(&seconds, dir.path());
    let ids: Vec<u8> = LearningManager::key_to_chars("テスト", &manager.char2_u8).expect("chars");
    let mut trie = TemporalLearningMemoryTrie::new();
    for i in 0..300 {
        let day = if i < 100 { 1060 } else { 1080 };
        let word = format!("語{i}");
        trie.memorize(
            &element(&word, "テスト", CIDData::一般名詞, -10.0),
            &ids,
            day,
        );
    }
    LongTermLearningMemory::update(&trie, dir.path()).expect("update");

    let check = |newest: &str| {
        let words: Vec<String> = stored_words(dir.path()).into_iter().map(|w| w.0).collect();
        assert_eq!(words.len(), 255, "{newest}");
        assert!(words.iter().any(|word| word == newest), "{newest}");
        assert!(words.iter().any(|word| word == "語299"));
        assert!(!words.iter().any(|word| word == "語99"));
        let metadata = fs::read(dir.path().join("memory.memorymetadata")).expect("metadata");
        assert_eq!(metadata.get(8), Some(&255), "{newest}");
    };
    check("語100");
    for newest in ["新語", "新語二"] {
        manager.update(&[element(newest, "テスト", CIDData::一般名詞, -10.0)]);
        assert!(manager.save().expect("save"));
        check(newest);
    }
}

/// 切り詰められた `memory.louds` は「無い」として扱い、次の保存で書き直す（ADR-061）。
#[test]
fn test_truncated_memory_louds_is_rewritten_by_the_next_save() {
    let dir = TmpDir::new("LearningMemoryTruncated");
    let mut manager = LearningManager::new(&resource_url());
    let _ = manager.update_config(get_config_for_memory_test(dir.path()));
    manager.update(&[element("テスト", "テスト", CIDData::一般名詞, -10.0)]);
    assert!(manager.save().expect("save"));
    let path = dir.path().join("memory.louds");
    fs::write(&path, DictionaryBuilder::make_louds_data(&[true, false])).expect("truncate");

    let mut store = DicdataStore::new(&resource_url(), false);
    let ids = char_ids(&store, "テスト");
    let mut state = store.prepare_state();
    state.update_learning_config(get_config_for_memory_test(dir.path()));
    assert!(learned(&mut store, &mut state, &ids).is_empty());

    manager.update(&[element("テスター", "テスター", CIDData::一般名詞, -12.0)]);
    assert!(manager.save().expect("save"));
    let mut state = store.prepare_state();
    state.update_learning_config(get_config_for_memory_test(dir.path()));
    assert!(!learned(&mut store, &mut state, &ids).is_empty());
}
