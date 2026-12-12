//! `Tests/KanaKanjiConverterModuleTests/DictionaryManagement/LOUDSTests.swift` の移植（1 件）。
//! 期待値は元のまま。辞書は `Tests/KanaKanjiConverterModuleTests/DictionaryMock` を直接読む。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use std::collections::HashMap;
use std::path::PathBuf;

use kana_kanji_converter::dictionary_management::data_structure::{DictionaryBuilder, Louds};
use swift_utils::{Character, characters};

fn resource_url() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Tests/KanaKanjiConverterModuleTests/DictionaryMock")
}

/// `loadCharIDs()`
fn load_char_ids() -> HashMap<Character, u8> {
    match std::fs::read(resource_url().join("louds/charID.chid")) {
        Ok(bytes) => {
            let string = String::from_utf8(bytes).expect("charID.chid is UTF-8");
            DictionaryBuilder::char_id_map(&string)
        }
        Err(_) => {
            println!("ファイルが見つかりませんでした");
            HashMap::new()
        }
    }
}

mod louds_tests {
    use super::*;

    #[test]
    fn test_search_node_index() {
        // データリソースの場所を指定する
        let resource = resource_url();
        let louds = Louds::load("シ", &resource);
        assert!(louds.is_some());
        let Some(louds) = louds else { return };
        let char_ids = load_char_ids();
        let key = "シカイ";
        let chars: Vec<u8> = characters(key)
            .iter()
            .map(|c| char_ids.get(c).copied().unwrap_or(u8::MAX))
            .collect();
        let index = louds.search_node_index(&chars);
        assert!(index.is_some());
        let Some(index) = index else { return };

        let shard = index / DictionaryBuilder::ENTRIES_PER_SHARD;
        let local = index % DictionaryBuilder::ENTRIES_PER_SHARD;
        let dicdata = Louds::get_data_for_loudstxt3(
            &format!("シ{shard}"),
            &[i64::try_from(local).expect("local fits")],
            None,
            &resource,
        );
        assert!(dicdata.iter().any(|d| d.word == "司会"));
        assert!(dicdata.iter().any(|d| d.word == "視界"));
        assert!(dicdata.iter().any(|d| d.word == "死界"));
    }
}
