//! `Tests/KanaKanjiConverterModuleTests/ConversionAlgorithms/FixedSizeHeapTests.swift` の移植（期待値は変えない）と、
//! swift-collections 1.7.7 の `Heap` の同点時の挙動の golden 照合。
//! `tests/golden/heap.json` は `tools/swift-golden` の `heap` モードが書いたもの。

use std::collections::HashSet;

use kana_kanji_converter::conversion_algorithms::zenzai::zenz::{FixedSizeHeap, Heap, HeapOrd};
use serde::Deserialize;

#[test]
fn test_insert_if_possible_keeps_top_k_elements() {
    let mut heap = FixedSizeHeap::<isize>::new(3);
    assert!(heap.insert_if_possible(1));
    assert!(heap.insert_if_possible(3));
    assert!(heap.insert_if_possible(2));
    assert!(!heap.insert_if_possible(0));
    assert!(heap.insert_if_possible(4));

    assert_eq!(heap.min(), Some(&2));
    assert_eq!(heap.max(), Some(&4));
    let unordered: HashSet<isize> = heap.unordered().iter().copied().collect();
    assert_eq!(unordered, HashSet::from([2, 3, 4]));
}

#[test]
fn test_insert_if_possible_return_value_when_full() {
    let mut heap = FixedSizeHeap::<isize>::new(2);
    assert!(heap.insert_if_possible(10));
    assert!(heap.insert_if_possible(20));
    assert!(!heap.insert_if_possible(5));
    assert!(heap.insert_if_possible(30));

    let unordered: HashSet<isize> = heap.unordered().iter().copied().collect();
    assert_eq!(unordered, HashSet::from([20, 30]));
}

// MARK: - Heap の golden

#[derive(Clone, Copy, Debug)]
struct Element {
    key: i64,
    id: i64,
}

impl HeapOrd for Element {
    fn lt(&self, other: &Self) -> bool {
        self.key < other.key
    }
}

#[derive(Deserialize)]
struct Op {
    op: String,
    key: Option<i64>,
    id: Option<i64>,
}

#[derive(Deserialize)]
struct Step {
    result: i64,
    unordered: Vec<i64>,
    max: i64,
    min: i64,
}

#[derive(Deserialize)]
struct Case {
    #[serde(rename = "keyRange")]
    key_range: i64,
    ops: Vec<Op>,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct File {
    cases: Vec<Case>,
}

fn id_of(element: Option<&Element>) -> i64 {
    element.map_or(-1, |element| element.id)
}

#[test]
fn heap_matches_swift_collections_with_many_ties() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/heap.json");
    let text = std::fs::read_to_string(path).expect("heap.json");
    let file: File = serde_json::from_str(&text).expect("heap.json の形");
    assert!(!file.cases.is_empty());
    let mut total = 0_usize;
    for (case_index, case) in file.cases.iter().enumerate() {
        assert_eq!(case.ops.len(), case.steps.len());
        let mut heap = Heap::<Element>::new();
        for (step_index, (op, step)) in case.ops.iter().zip(&case.steps).enumerate() {
            let element = || Element {
                key: op.key.expect("key"),
                id: op.id.expect("id"),
            };
            let mut result = -1;
            match op.op.as_str() {
                "insert" => heap.insert(element()),
                "replaceMin" => result = heap.replace_min(element()).id,
                "replaceMax" => result = heap.replace_max(element()).id,
                "popMax" => result = id_of(heap.pop_max().as_ref()),
                "popMin" => result = id_of(heap.pop_min().as_ref()),
                other => unreachable!("未知の操作 {other}"),
            }
            let label = format!(
                "case {case_index} (keyRange {}) step {step_index}",
                case.key_range
            );
            assert_eq!(result, step.result, "{label}: 戻り値");
            let unordered: Vec<i64> = heap.unordered().iter().map(|e| e.id).collect();
            assert_eq!(unordered, step.unordered, "{label}: unordered");
            assert_eq!(id_of(heap.max()), step.max, "{label}: max");
            assert_eq!(id_of(heap.min()), step.min, "{label}: min");
            total += 1;
        }
    }
    assert_eq!(total, 3200);
}
