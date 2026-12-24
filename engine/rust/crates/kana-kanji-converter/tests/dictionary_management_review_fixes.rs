//! 独立審査の指摘（元の Swift と挙動が違った 3 点）を固定するテスト。
//!
//! 1. 「今日」を、元と同じ位置（必要になった所）で初めて読む（時計が 2022-01-08 UTC より前だと trap するため）。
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
    LearningConfig, LearningManager, LongTermLearningMemory,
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

/// 2021-12-01 00:00:00 UTC（`today` が trap する 2022-01-08 UTC より前）の時計で作る。
fn manager_in_2021() -> LearningManager {
    LearningManager::with_clock(&resource_url(), Arc::new(|| 1_638_316_800.0))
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

#[test]
fn test_update_of_single_particle_does_not_read_today() {
    let dir = TmpDir::new("ReviewFixToday");
    let mut manager = manager_in_2021();
    let _ = manager.update_config(config(dir.path()));
    // 助詞 1 語: needWValueMemory が偽で memorize されず、1 語なので bigram・全体も作らない。
    let particle = DicdataElement::new(
        "が",
        "ガ",
        200,
        200,
        MIDData::一般.mid(),
        -10.0,
        0.0,
        DicdataElementMetadata::EMPTY,
    );
    manager.update(std::slice::from_ref(&particle));
}

#[test]
fn test_update_of_invalid_text_does_not_read_today() {
    let dir = TmpDir::new("ReviewFixToday");
    let mut manager = manager_in_2021();
    let _ = manager.update_config(config(dir.path()));
    manager
        .char2_u8
        .insert(Character::new("\t").expect("tab"), 255);
    // タブを含む語は memorize の最初の検証で弾かれ、「今日」は読まれない。
    let invalid = noun("テ\tスト", "テスト");
    manager.update(std::slice::from_ref(&invalid));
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
