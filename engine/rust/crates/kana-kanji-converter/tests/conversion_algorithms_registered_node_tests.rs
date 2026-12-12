//! `Tests/KanaKanjiConverterModuleTests/ConversionAlgorithms/RegisteredNodeTests.swift`
//!
//! 期待値は元のまま。

use kana_kanji_converter::conversion_algorithms::{LatticeRange, RegisteredNode};
use kana_kanji_converter::converter_api::{Candidate, CandidateData, ClauseDataUnit};
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata,
};
use kana_kanji_converter::input_management::ComposingCount;

/// `DicdataElement(word:ruby:cid:mid:value:)`
fn element(word: &str, ruby: &str, cid: CIDData, mid: i64, value: f32) -> DicdataElement {
    DicdataElement::with_cid(
        word,
        ruby,
        cid.cid(),
        mid,
        value,
        0.0,
        DicdataElementMetadata::EMPTY,
    )
}

#[test]
fn test_bos_node() {
    let bos = RegisteredNode::bos_node();
    assert_eq!(bos.range(), LatticeRange::zero());
    assert!(bos.prev().is_none());
    assert_eq!(bos.total_value(), 0.0);
    assert_eq!(bos.data().rcid, CIDData::Bos.cid());
}

#[test]
fn test_from_last_candidate() {
    let candidate = Candidate::simple(
        "我輩は猫",
        -20.0,
        ComposingCount::InputCount(7),
        100,
        vec![element(
            "我輩は猫",
            "ワガハイハネコ",
            CIDData::一般名詞,
            100,
            -20.0,
        )],
    );
    let bos = RegisteredNode::from_last_candidate(&candidate);
    assert_eq!(bos.range(), LatticeRange::zero());
    assert!(bos.prev().is_none());
    assert_eq!(bos.total_value(), 0.0);
    assert_eq!(bos.data().rcid, CIDData::一般名詞.cid());
    assert_eq!(bos.data().mid, 100);
}

#[test]
fn test_get_candidate_data() {
    let bos = RegisteredNode::bos_node();
    let node1 = RegisteredNode::new(
        element("我輩", "ワガハイ", CIDData::一般名詞, 1, -5.0),
        Some(bos),
        -10.0,
        LatticeRange::Input { from: 0, to: 4 },
    );
    let node2 = RegisteredNode::new(
        element("は", "ハ", CIDData::係助詞ハ, 2, -2.0),
        Some(node1.clone()),
        -13.0,
        LatticeRange::Input { from: 4, to: 5 },
    );
    let node3 = RegisteredNode::new(
        element("猫", "ネコ", CIDData::一般名詞, 3, -4.0),
        Some(node2.clone()),
        -20.0,
        LatticeRange::Input { from: 5, to: 7 },
    );
    let node4 = RegisteredNode::new(
        element("です", "デス", CIDData::助動詞デス基本形, 4, -3.0),
        Some(node3.clone()),
        -25.0,
        LatticeRange::Input { from: 7, to: 9 },
    );
    let result = node4.get_candidate_data();
    let mut clause1 = ClauseDataUnit::new();
    clause1.text = "我輩は".to_owned();
    clause1.next_lcid = CIDData::一般名詞.cid();
    clause1.ranges = vec![
        LatticeRange::Input { from: 0, to: 0 },
        LatticeRange::Input { from: 0, to: 4 },
        LatticeRange::Input { from: 4, to: 5 },
    ]; // (0, 0) はBOSのためのダミー
    clause1.mid = 1;

    let mut clause2 = ClauseDataUnit::new();
    clause2.text = "猫です".to_owned();
    clause2.next_lcid = CIDData::Eos.cid();
    clause2.ranges = vec![
        LatticeRange::Input { from: 5, to: 7 },
        LatticeRange::Input { from: 7, to: 9 },
    ];
    clause2.mid = 3;

    let expected_result = CandidateData::new(
        vec![(clause1, -13.0), (clause2, -25.0)],
        vec![
            node1.data().clone(),
            node2.data().clone(),
            node3.data().clone(),
            node4.data().clone(),
        ],
    );
    assert_eq!(result.data, expected_result.data);
    assert_eq!(
        result.clauses.iter().map(|c| c.1).collect::<Vec<_>>(),
        expected_result
            .clauses
            .iter()
            .map(|c| c.1)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        result.clauses.iter().map(|c| &c.0).collect::<Vec<_>>(),
        expected_result
            .clauses
            .iter()
            .map(|c| &c.0)
            .collect::<Vec<_>>()
    );
}
