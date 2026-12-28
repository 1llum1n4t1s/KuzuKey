//! `Tests/KanaKanjiConverterModuleTests/DictionaryManagement/LOUDSTests.swift` の移植（1 件）。
//! 期待値は元のまま。辞書は `Tests/KanaKanjiConverterModuleTests/DictionaryMock` を直接読む。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use std::collections::HashMap;
use std::path::PathBuf;

use kana_kanji_converter::dictionary_management::data_structure::{
    DictionaryBuilder, Louds, LoudsFiles,
};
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

/// 学習・ユーザー辞書の LOUDS は、`loudschars2` と数が合わなければ読まない（ADR-061）。
#[test]
fn test_malformed_user_louds_is_rejected() {
    let dir = std::env::temp_dir().join(format!("LoudsInvalid-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create dir");
    let louds = dir.join("user.louds");
    let chars = dir.join("user.loudschars2");
    let check = || Louds::check_user_files(&dir, "user").expect("check");
    assert_eq!(check(), LoudsFiles::Missing);

    // ノード 3 つ（根の 2 つと子 1 つ）
    let bits = DictionaryBuilder::make_louds_data(&[true, false, true, false, false]);
    std::fs::write(&louds, &bits).expect("louds");
    std::fs::write(&chars, [0, 0, 1]).expect("chars");
    assert_eq!(check(), LoudsFiles::Valid);
    assert!(Louds::load_user_dictionary(&dir).is_some());

    for (bytes, nodes) in [
        (Vec::new(), vec![0, 0, 1]),
        (bits[..4].to_vec(), vec![0, 0, 1]),
        ([bits.clone(), bits.clone()].concat(), vec![0, 0, 1]),
        (bits.clone(), vec![0, 0]),
        (bits.clone(), vec![0, 0, 1, 1]),
        (bits.clone(), vec![0]),
        (bits.clone(), Vec::new()),
    ] {
        std::fs::write(&louds, &bytes).expect("louds");
        std::fs::write(&chars, &nodes).expect("chars");
        assert_eq!(check(), LoudsFiles::Invalid, "{} {nodes:?}", bytes.len());
        assert!(Louds::load_user_dictionary(&dir).is_none());
    }
    std::fs::remove_dir_all(&dir).expect("remove");
}

/// 同梱の辞書の LOUDS は、どれもこの条件を満たす（学習の書き出しと同じ形）。
#[test]
fn test_bundled_louds_files_pass_the_check() {
    for dictionary in [
        resource_url(),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
            "../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
        ),
    ] {
        let directory = dictionary.join("louds");
        let mut count = 0;
        for entry in std::fs::read_dir(&directory).expect("read dir") {
            let path = entry.expect("entry").path();
            if path.extension().is_none_or(|e| e != "louds") {
                continue;
            }
            let name = path.file_stem().expect("stem").to_string_lossy().into_owned();
            assert_eq!(
                Louds::check_user_files(&directory, &name).expect("check"),
                LoudsFiles::Valid,
                "{name}"
            );
            count += 1;
        }
        assert!(count > 0);
    }
}
