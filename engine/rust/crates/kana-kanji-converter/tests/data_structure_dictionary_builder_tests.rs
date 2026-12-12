//! `Tests/KanaKanjiConverterModuleTests/DictionaryManagement/DictionaryBuilderTests.swift` の移植（15 件）。
//! 期待値は元のまま。
#![expect(
    clippy::indexing_slicing,
    reason = "テストの補助関数。固定の入力の切り出しで、範囲外ならテストが失敗してよい"
)]
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。固定の入力・一時フォルダーの操作で、失敗したらテストが失敗してよい"
)]

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use kana_kanji_converter::dictionary_management::data_structure::{
    DictionaryBuilder, Louds, Loudstxt3Builder, Loudstxt3Group, Loudstxt3Item, Row,
    compare_characters,
};
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use swift_utils::array_utils::flat_map_set;
use swift_utils::{Character, characters};

const ROW_BYTES: usize = 10;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// 一時フォルダー（Drop で消す）。
struct TmpDir(PathBuf);

impl TmpDir {
    fn new(name: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("AzooKeyTests-{name}-{}-{n}", std::process::id()));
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

fn shard_components(node_index: usize) -> (usize, usize) {
    let per = DictionaryBuilder::ENTRIES_PER_SHARD;
    (node_index / per, node_index % per)
}

fn char_map(chars: &[Character]) -> HashMap<Character, u8> {
    let mut map: HashMap<Character, u8> = HashMap::new();
    let mut next: u8 = 1; // 0 is reserved in LOUDS
    for c in chars {
        if !map.contains_key(c) {
            map.insert(c.clone(), next);
            next = next.wrapping_add(1);
        }
    }
    map
}

fn to_ids(s: &str, map: &HashMap<Character, u8>) -> Vec<u8> {
    characters(s)
        .iter()
        .filter_map(|c| map.get(c).copied())
        .collect()
}

fn entry(word: &str, ruby: &str, lcid: i64, rcid: i64, mid: i64, value: f32) -> DicdataElement {
    DicdataElement::new(
        word,
        ruby,
        lcid,
        rcid,
        mid,
        value,
        0.0,
        DicdataElementMetadata::EMPTY,
    )
}

fn sample_entries() -> Vec<DicdataElement> {
    vec![
        // あ
        entry("亜", "あ", 10, 10, 1, -100.0),
        entry("阿", "あ", 10, 10, 2, -90.0),
        // あい
        entry("愛", "あい", 11, 11, 3, -80.0),
        entry("藍", "あい", 11, 11, 4, -70.0),
        // い
        entry("胃", "い", 12, 12, 5, -60.0),
        // か
        entry("蚊", "か", 13, 13, 6, -50.0),
    ]
}

/// `Array(entries.flatMapSet { Array($0.ruby) }).sorted()`
fn sorted_ruby_chars(entries: &[DicdataElement]) -> Vec<Character> {
    let mut chars: Vec<Character> = flat_map_set(entries, |e| characters(&e.ruby))
        .into_iter()
        .collect();
    chars.sort_by(compare_characters);
    chars
}

// loudstxt3 header helpers
fn header_count(data: &[u8]) -> usize {
    usize::from(data[0]) | (usize::from(data[1]) << 8)
}

fn header_offsets(data: &[u8]) -> Vec<usize> {
    let count = header_count(data);
    (0..count)
        .map(|i| {
            let base = 2 + i * 4;
            usize::from(data[base])
                | (usize::from(data[base + 1]) << 8)
                | (usize::from(data[base + 2]) << 16)
                | (usize::from(data[base + 3]) << 24)
        })
        .collect()
}

fn entry_slice(data: &[u8], i: usize) -> &[u8] {
    let offs = header_offsets(data);
    let start = offs[i];
    let end = if i == offs.len() - 1 {
        data.len()
    } else {
        offs[i + 1]
    };
    &data[start..end]
}

fn assert_exists(path: &Path) {
    assert!(path.exists(), "Missing file: {}", path.display());
}

fn idx(local: usize) -> i64 {
    i64::try_from(local).expect("fits")
}

mod dictionary_builder_tests {
    use super::*;

    #[test]
    fn test_export_and_load_user_dictionary_round_trip() {
        let dir = TmpDir::new("userdict");
        let entries = sample_entries();
        let cmap = char_map(&sorted_ruby_chars(&entries));

        DictionaryBuilder::export_dictionary(&entries, dir.path(), "user", false, &cmap, None)
            .expect("export");

        // LOUDS
        let Some(louds) = Louds::load_user_dictionary(dir.path()) else {
            panic!("Failed to load exported user LOUDS");
        };

        // Verify each ruby is searchable and its shard contains expected words
        for ruby in ["あ", "あい", "い", "か"] {
            let ids = to_ids(ruby, &cmap);
            let Some(node_index) = louds.search_node_index(&ids) else {
                panic!("searchNodeIndex failed for {ruby}");
            };
            let (shard, local) = shard_components(node_index);
            let dic = Louds::get_user_dictionary_data_for_loudstxt3(
                &format!("user{shard}"),
                &[idx(local)],
                None,
                dir.path(),
            );
            let words: Vec<&str> = dic
                .iter()
                .filter(|d| d.ruby == ruby)
                .map(|d| d.word.as_str())
                .collect();
            assert!(!words.is_empty(), "No words for ruby {ruby}");
        }
    }

    #[test]
    fn test_export_shard_by_first_char_round_trip() {
        // Create a parent dir with nested "louds" to match LOUDS.load expectations
        let parent = TmpDir::new("default-sharded");
        let louds_dir = parent.path().join("louds");
        fs::create_dir_all(&louds_dir).expect("create louds dir");

        let entries = sample_entries();
        let cmap = char_map(&sorted_ruby_chars(&entries));

        DictionaryBuilder::export_dictionary(&entries, &louds_dir, "ignored", true, &cmap, None)
            .expect("export");

        // Only test first-character shard "あ" which should exist
        // Filenames are escaped; load via escaped identifier (UTF-16 hex chunks)
        let escaped_a = DictionaryBuilder::escaped_identifier("あ");
        assert_eq!(escaped_a, "[3042]");
        let Some(louds_a) = Louds::load(&escaped_a, parent.path()) else {
            panic!("Failed to load sharded LOUDS for あ");
        };
        // Search あい and verify candidates
        let ids = to_ids("あい", &cmap);
        let Some(node_index) = louds_a.search_node_index(&ids) else {
            panic!("searchNodeIndex failed for あい");
        };
        let (shard, local) = shard_components(node_index);
        let dic = Louds::get_data_for_loudstxt3(
            &format!("{escaped_a}{shard}"),
            &[idx(local)],
            None,
            parent.path(),
        );
        let words: HashSet<&str> = dic
            .iter()
            .filter(|d| d.ruby == "あい")
            .map(|d| d.word.as_str())
            .collect();
        assert!(["愛", "藍"].iter().all(|w| words.contains(w)));
    }

    #[test]
    fn test_loudstxt3_builder_binary_parse_consistency() {
        // Directly exercise Loudstxt3Builder.makeBinary + LOUDS.parseBinary
        let groups: Vec<Loudstxt3Group> = vec![
            (
                "か".to_owned(),
                vec![Row::new("蚊", 1, 1, 1, -1.0), Row::new("課", 2, 2, 2, -2.0)],
            ),
            ("き".to_owned(), vec![Row::new("木", 3, 3, 3, -3.0)]),
        ];
        let data = Loudstxt3Builder::make_binary(&groups);
        assert_eq!(header_count(&data), groups.len());
        for (i, group) in groups.iter().enumerate() {
            let slice = entry_slice(&data, i);
            let parsed = Louds::parse_binary(slice);
            // parseBinary yields exactly rows.count elements, each with ruby set from the first field
            assert_eq!(parsed.len(), group.1.len());
            assert!(parsed.iter().all(|d| d.ruby == group.0));
            let parsed_words: HashSet<&str> = parsed.iter().map(|d| d.word.as_str()).collect();
            let expected: HashSet<&str> = group.1.iter().map(|r| r.word.as_str()).collect();
            assert_eq!(parsed_words, expected);
        }
    }

    #[test]
    fn test_loudstxt3_writers_omit_tab_rows_without_moving_slots() {
        let invalid_word = Row::new("表\t記", 1, 1, 1, -1.0);
        let valid = Row::new("表記", 2, 3, 4, -2.0);
        let groups: Vec<Loudstxt3Group> = vec![
            ("ヨ\tミ".to_owned(), vec![valid.clone()]),
            ("ヨミ".to_owned(), vec![invalid_word, valid.clone()]),
            ("ツギ".to_owned(), vec![valid.clone()]),
        ];
        let data = Loudstxt3Builder::make_binary(&groups);
        assert_eq!(header_count(&data), 3);
        assert!(Louds::parse_binary(entry_slice(&data, 0)).is_empty());
        for index in [1, 2] {
            let rows = Louds::parse_binary(entry_slice(&data, index));
            assert_eq!(
                rows.iter().map(|d| d.word.as_str()).collect::<Vec<_>>(),
                ["表記"]
            );
            assert_eq!(
                rows.iter().map(|d| d.ruby.as_str()).collect::<Vec<_>>(),
                [groups[index].0.as_str()]
            );
            assert_eq!(rows.iter().map(|d| d.lcid).collect::<Vec<_>>(), [2]);
            assert_eq!(rows.iter().map(|d| d.rcid).collect::<Vec<_>>(), [3]);
            assert_eq!(rows.iter().map(|d| d.mid).collect::<Vec<_>>(), [4]);
        }

        let dir = TmpDir::new("tab-rows");
        let url = dir.path().join("user0.loudstxt3");
        let items: Vec<Loudstxt3Item> = vec![
            (1, groups[0].0.clone(), groups[0].1.clone()),
            (3, groups[1].0.clone(), groups[1].1.clone()),
            (5, groups[2].0.clone(), groups[2].1.clone()),
        ];
        Loudstxt3Builder::write_aligned(&items, &url, 8).expect("write");
        let aligned = fs::read(&url).expect("read");
        assert!(Louds::parse_loudstxt3_binary(&aligned, &[1]).is_empty());
        let parsed = Louds::parse_loudstxt3_binary(&aligned, &[3, 5]);
        assert_eq!(
            parsed.iter().map(|d| d.word.as_str()).collect::<Vec<_>>(),
            ["表記", "表記"]
        );
        assert_eq!(
            parsed.iter().map(|d| d.ruby.as_str()).collect::<Vec<_>>(),
            ["ヨミ", "ツギ"]
        );
    }

    #[test]
    fn test_export_omits_tabs_in_ruby_and_word() {
        let dir = TmpDir::new("export-tabs");
        let with_cid = |word: &str, ruby: &str, cid: i64, mid: i64, value: f32| {
            DicdataElement::with_cid(
                word,
                ruby,
                cid,
                mid,
                value,
                0.0,
                DicdataElementMetadata::EMPTY,
            )
        };
        let entries = [
            with_cid("愛", "アイ", 1, 1, -1.0),
            with_cid("あ\tい", "アイ", 2, 2, -2.0),
            with_cid("藍", "ア\tイ", 3, 3, -3.0),
        ];
        let cmap = char_map(&[
            Character::from_char('ア'),
            Character::from_char('イ'),
            Character::from_char('\t'),
        ]);
        DictionaryBuilder::export_dictionary(&entries, dir.path(), "user", false, &cmap, None)
            .expect("export");
        let louds = Louds::load_user_dictionary(dir.path()).expect("load");
        assert!(louds.search_node_index(&to_ids("ア\tイ", &cmap)).is_none());
        let index = louds
            .search_node_index(&to_ids("アイ", &cmap))
            .expect("アイ");
        let (shard, local) = shard_components(index);
        let parsed = Louds::get_user_dictionary_data_for_loudstxt3(
            &format!("user{shard}"),
            &[idx(local)],
            None,
            dir.path(),
        );
        assert_eq!(
            parsed.iter().map(|d| d.word.as_str()).collect::<Vec<_>>(),
            ["愛"]
        );
        assert_eq!(parsed.iter().map(|d| d.lcid).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn test_word_omission_exact_match_only() {
        // When word == ruby (exact), writer should omit the word (empty field).
        // When word == ruby.toKatakana(), current behavior should NOT omit.
        let groups: Vec<Loudstxt3Group> = vec![
            (
                "あい".to_owned(),
                vec![
                    Row::new("あい", 1, 1, 1, -1.0), // exact match -> omitted
                    Row::new("アイ", 2, 2, 2, -2.0), // katakana, not omitted
                ],
            ),
            (
                "か".to_owned(),
                vec![Row::new("カ", 3, 3, 3, -3.0)], // katakana, not omitted
            ),
        ];
        let data = Loudstxt3Builder::make_binary(&groups);

        // Entry 0: ruby "あい", rows: ["あい", "アイ"]
        {
            let slice = entry_slice(&data, 0);
            // numeric area = 2 + 10*rowCount bytes (relative to slice)
            let body_offset = 2 + ROW_BYTES * groups[0].1.len();
            assert!(slice.len() >= body_offset);
            let text = String::from_utf8_lossy(&slice[body_offset..]);
            assert_eq!(text, "あい\t\tアイ");
            // Parse consistency
            let parsed = Louds::parse_binary(slice);
            let parsed_words: HashSet<&str> = parsed.iter().map(|d| d.word.as_str()).collect();
            assert_eq!(parsed_words, HashSet::from(["あい", "アイ"]));
            assert!(parsed.iter().all(|d| d.ruby == "あい"));
        }

        // Entry 1: ruby "か", rows: ["カ"]
        {
            let slice = entry_slice(&data, 1);
            let body_offset = 2 + ROW_BYTES * groups[1].1.len();
            assert!(slice.len() >= body_offset);
            let text = String::from_utf8_lossy(&slice[body_offset..]);
            assert_eq!(text, "か\tカ");
            // Parse consistency
            let parsed = Louds::parse_binary(slice);
            assert_eq!(parsed.len(), 1);
            assert_eq!(parsed.first().map(|d| d.ruby.as_str()), Some("か"));
            assert_eq!(parsed.first().map(|d| d.word.as_str()), Some("カ"));
        }
    }

    #[test]
    fn test_escaped_identifier_filenames() {
        // Verify that shards for special first characters are escaped in filenames.
        // and that loading via DicdataStore with the raw character succeeds.
        let parent = TmpDir::new("escaped-id");
        let louds_dir = parent.path().join("louds");
        fs::create_dir_all(&louds_dir).expect("create louds dir");

        let entries = [
            entry("スペース", " ", 10, 10, 1, -10.0),
            entry("スラッシュ", "/", 11, 11, 2, -11.0),
        ];
        let cmap = char_map(&sorted_ruby_chars(&entries));

        DictionaryBuilder::export_dictionary(&entries, &louds_dir, "ignored", true, &cmap, None)
            .expect("export");

        // Files exist with escaped identifiers
        let escaped_space = DictionaryBuilder::escaped_identifier(" "); // [0020]
        let escaped_slash = DictionaryBuilder::escaped_identifier("/"); // [002F]
        assert_exists(&louds_dir.join(format!("{escaped_space}.louds")));
        assert_exists(&louds_dir.join(format!("{escaped_slash}.louds")));
        // At least shard 0 should exist for both
        assert_exists(&louds_dir.join(format!("{escaped_space}0.loudstxt3")));
        assert_exists(&louds_dir.join(format!("{escaped_slash}0.loudstxt3")));

        // Loading via DicdataStore with raw identifiers should resolve using escape mapping
        let mut store = DicdataStore::new(parent.path(), false);
        let mut state = store.prepare_state();
        let Some(louds_space) = store.load_louds(" ", &mut state) else {
            panic!("Failed to load LOUDS for space via DicdataStore");
        };
        let Some(louds_slash) = store.load_louds("/", &mut state) else {
            panic!("Failed to load LOUDS for slash via DicdataStore");
        };

        // Search both entries
        let Some(i) = louds_space.search_node_index(&to_ids(" ", &cmap)) else {
            panic!("space ruby not found in LOUDS");
        };
        let (shard, local) = shard_components(i);
        let dic = Louds::get_data_for_loudstxt3(
            &format!("{escaped_space}{shard}"),
            &[idx(local)],
            None,
            parent.path(),
        );
        assert!(dic.iter().any(|d| d.word == "スペース" && d.ruby == " "));
        let Some(i) = louds_slash.search_node_index(&to_ids("/", &cmap)) else {
            panic!("slash ruby not found in LOUDS");
        };
        let (shard, local) = shard_components(i);
        let dic = Louds::get_data_for_loudstxt3(
            &format!("{escaped_slash}{shard}"),
            &[idx(local)],
            None,
            parent.path(),
        );
        assert!(dic.iter().any(|d| d.word == "スラッシュ" && d.ruby == "/"));
    }

    #[test]
    fn test_aligned2048_empty_slots_are_parsable() {
        // Build a shard with sparse items and ensure empty slots are valid (2-byte zero header)
        let dir = TmpDir::new("aligned-2048");
        let url = dir.path().join("shard.loudstxt3");

        let items: Vec<Loudstxt3Item> = vec![
            (5, "あ".to_owned(), vec![Row::new("亜", 1, 1, 1, -1.0)]),
            (
                300,
                "か".to_owned(),
                vec![Row::new("蚊", 2, 2, 2, -2.0), Row::new("課", 3, 3, 3, -3.0)],
            ),
        ];
        Loudstxt3Builder::write_aligned2048(&items, &url).expect("write");

        let data = fs::read(&url).expect("read");
        assert_eq!(header_count(&data), DictionaryBuilder::ENTRIES_PER_SHARD);

        // Empty slot should produce a slice with at least 2 bytes and parse to empty
        for empty_idx in [0, 1, 2, 10] {
            if items.iter().any(|item| item.0 == empty_idx) {
                continue;
            }
            let slice = entry_slice(&data, empty_idx);
            assert!(slice.len() >= 2);
            assert_eq!(Louds::parse_binary(slice).len(), 0);
        }

        // Non-empty slots should round-trip
        {
            let parsed = Louds::parse_binary(entry_slice(&data, 5));
            assert_eq!(parsed.len(), 1);
            assert_eq!(parsed.first().map(|d| d.ruby.as_str()), Some("あ"));
            assert_eq!(parsed.first().map(|d| d.word.as_str()), Some("亜"));
        }
        {
            let parsed = Louds::parse_binary(entry_slice(&data, 300));
            let parsed_words: HashSet<&str> = parsed.iter().map(|d| d.word.as_str()).collect();
            assert_eq!(parsed_words, HashSet::from(["蚊", "課"]));
            assert!(parsed.iter().all(|d| d.ruby == "か"));
        }
    }

    #[test]
    fn test_export_with_custom_shard_shift_writes_aligned_files() {
        // Use shardShift=10 (entriesPerShard=1024) just for writing, and verify file shape and content.
        let dir = TmpDir::new("custom-shardshift");

        let entries = [
            entry("亜", "あ", 10, 10, 1, -10.0),
            entry("蚊", "か", 13, 13, 6, -12.0),
        ];
        let cmap = char_map(&sorted_ruby_chars(&entries));

        DictionaryBuilder::export_dictionary(&entries, dir.path(), "user", false, &cmap, Some(10))
            .expect("export");

        // Load LOUDS to compute node indices (independent of shardShift).
        let Some(louds) = Louds::load_user_dictionary(dir.path()) else {
            panic!("Failed to load exported user LOUDS");
        };
        let check = |ruby: &str, expected: &str| {
            let ids = to_ids(ruby, &cmap);
            let Some(index) = louds.search_node_index(&ids) else {
                panic!("index missing for {ruby}");
            };
            let shard = index / 1024;
            let local = index % 1024;
            // Verify header count of the written file is 1024
            let url = dir.path().join(format!("user{shard}.loudstxt3"));
            let data = fs::read(&url).expect("read");
            assert_eq!(header_count(&data), 1024);
            // Parse by helper (matches writer’s alignment)
            let parsed = Louds::parse_binary(entry_slice(&data, local));
            assert!(parsed.iter().any(|d| d.ruby == ruby && d.word == expected));
        };
        check("あ", "亜");
        check("か", "蚊");
    }

    // MARK: - escapedIdentifier tests (migrated from EscapedIdentifierTests)
    #[test]
    fn test_escaped_identifier_ascii_letters() {
        assert_eq!(DictionaryBuilder::escaped_identifier("a"), "[0061]");
        assert_eq!(DictionaryBuilder::escaped_identifier("A"), "[0041]");
        assert_eq!(DictionaryBuilder::escaped_identifier("z"), "[007A]");
        assert_eq!(DictionaryBuilder::escaped_identifier("Z"), "[005A]");
    }

    #[test]
    fn test_escaped_identifier_ascii_symbols_and_space() {
        assert_eq!(DictionaryBuilder::escaped_identifier(" "), "[0020]");
        assert_eq!(DictionaryBuilder::escaped_identifier("/"), "[002F]");
        assert_eq!(DictionaryBuilder::escaped_identifier("\\"), "[005C]");
        assert_eq!(DictionaryBuilder::escaped_identifier("\n"), "[000A]");
    }

    #[test]
    fn test_escaped_identifier_hiragana_katakana_kanji() {
        assert_eq!(DictionaryBuilder::escaped_identifier("あ"), "[3042]");
        assert_eq!(DictionaryBuilder::escaped_identifier("ア"), "[30A2]");
        assert_eq!(DictionaryBuilder::escaped_identifier("漢"), "[6F22]");
    }

    #[test]
    fn test_escaped_identifier_multi_scalar_emoji_flag() {
        // 🇯🇵 = U+1F1EF U+1F1F5 -> UTF-16: D83C DDEF D83C DDF5
        assert_eq!(
            DictionaryBuilder::escaped_identifier("🇯🇵"),
            "[D83C_DDEF_D83C_DDF5]"
        );
    }

    #[test]
    fn test_escaped_identifier_reserved_identifiers_remain_unchanged() {
        assert_eq!(DictionaryBuilder::escaped_identifier("user"), "user");
        assert_eq!(DictionaryBuilder::escaped_identifier("memory"), "memory");
        assert_eq!(
            DictionaryBuilder::escaped_identifier("user_shortcuts"),
            "user_shortcuts"
        );
    }

    #[test]
    fn test_escaped_identifier_empty_string() {
        assert_eq!(DictionaryBuilder::escaped_identifier(""), "[]");
    }
}
