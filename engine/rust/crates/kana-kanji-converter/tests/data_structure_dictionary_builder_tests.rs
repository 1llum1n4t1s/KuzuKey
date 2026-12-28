//! `Tests/KanaKanjiConverterModuleTests/DictionaryManagement/DictionaryBuilderTests.swift` の移植。
//! 期待値は元のまま。書き出しのバイト一致と読み込みの照合（`data_structure_golden.rs`）が覆う分は省いた。
#![expect(
    clippy::indexing_slicing,
    reason = "テストの補助関数。固定の入力の切り出しで、範囲外ならテストが失敗してよい"
)]
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。固定の入力・一時フォルダーの操作で、失敗したらテストが失敗してよい"
)]

use std::collections::HashMap;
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
    fn test_escaped_identifier_reserved_and_empty_identifiers() {
        assert_eq!(DictionaryBuilder::escaped_identifier(""), "[]");
        assert_eq!(DictionaryBuilder::escaped_identifier("user"), "user");
        assert_eq!(DictionaryBuilder::escaped_identifier("memory"), "memory");
        assert_eq!(
            DictionaryBuilder::escaped_identifier("user_shortcuts"),
            "user_shortcuts"
        );
    }
}
