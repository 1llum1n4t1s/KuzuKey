//! `Tests/KanaKanjiConverterModuleTests/DictionaryManagement/DicdataStoreTests.swift` の移植（1 件）。期待値は元のまま。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use kana_kanji_converter::dictionary_management::data_structure::{
    DictionaryBuilder, compare_characters,
};
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use swift_utils::array_utils::flat_map_set;
use swift_utils::{Character, characters};

fn char_map(chars: &[Character]) -> HashMap<Character, u8> {
    let mut map: HashMap<Character, u8> = HashMap::new();
    let mut next: u8 = 1;
    for c in chars {
        if !map.contains_key(c) {
            map.insert(c.clone(), next);
            next += 1;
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

fn dictionary_mock_url() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Tests/KanaKanjiConverterModuleTests/DictionaryMock")
}

#[test]
fn test_export_user_dictionary_and_read_via_dicdata_store() {
    // 1) Prepare sample user entries and export via DictionaryBuilder.exportDictionary
    let user_dir =
        std::env::temp_dir().join(format!("AzooKeyTests-user-export-{}", std::process::id()));
    let _ = fs::remove_dir_all(&user_dir);
    fs::create_dir_all(&user_dir).expect("create dir");
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(user_dir.clone());

    let entry = |word: &str, ruby: &str, lcid: i64, mid: i64, value: f32| {
        DicdataElement::new(
            word,
            ruby,
            lcid,
            lcid,
            mid,
            value,
            0.0,
            DicdataElementMetadata::EMPTY,
        )
    };
    let entries = [
        entry("亜", "あ", 10, 1, -100.0),
        entry("阿", "あ", 10, 2, -90.0),
        entry("蚊", "か", 13, 6, -50.0),
    ];
    let mut chars: Vec<Character> = flat_map_set(&entries, |e| characters(&e.ruby))
        .into_iter()
        .collect();
    chars.sort_by(compare_characters);
    let cmap = char_map(&chars);

    DictionaryBuilder::export_dictionary(&entries, &user_dir, "user", false, &cmap, None)
        .expect("export");

    // 2) Wire DicdataStore with DictionaryMock as system dictionary, but point user URL to our export
    let mut store = DicdataStore::new(&dictionary_mock_url(), false);
    let mut state = store.prepare_state();
    state.update_user_dictionary_url(&user_dir, false);

    // 3) Load LOUDS for user via store and get node index using the same char-map used to export
    let Some(louds) = store.load_louds("user", &mut state) else {
        panic!("Failed to load LOUDS for user");
    };
    // Perfect match for ruby "あ"
    let ids_a = to_ids("あ", &cmap);
    let Some(index_a) = louds.search_node_index(&ids_a) else {
        panic!("searchNodeIndex failed for user ruby 'あ'");
    };

    // 4) Fetch dicdata via DicdataStore API and validate entries + metadata
    let got = store.get_dicdata_from_loudstxt3("user", &[index_a], &state);
    let words_a: HashSet<String> = got
        .iter()
        .filter(|d| d.ruby == "あ")
        .map(|d| d.word.clone())
        .collect();
    let expected: HashSet<String> = ["亜".to_string(), "阿".to_string()].into_iter().collect();
    assert!(words_a.is_superset(&expected));
    // User dictionary entries should carry isFromUserDictionary metadata
    assert!(got.iter().all(|d| {
        d.metadata
            .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY)
    }));

    // 5) Also check ruby "か"
    if let Some(index_k) = louds.search_node_index(&to_ids("か", &cmap)) {
        let v = store.get_dicdata_from_loudstxt3("user", &[index_k], &state);
        assert!(v.iter().any(|d| d.ruby == "か" && d.word == "蚊"));
    } else {
        panic!("searchNodeIndex failed for user ruby 'か'");
    }
}
