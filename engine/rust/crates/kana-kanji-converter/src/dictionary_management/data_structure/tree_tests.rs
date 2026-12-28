//! LOUDS の形の検査（ADR-061・063）を通ったビット列は、どの操作でも panic しないことを固定する。

use super::{Louds, is_tree};
use crate::dictionary_management::data_structure::MovingTowardPrefixSearchHelper;

/// `bit(i)` が 1 の所を 1 にした `length` ビット。上位ビットから並べ、余りは 1 で埋める
fn words(length: usize, bit: impl Fn(usize) -> bool) -> Vec<u64> {
    let mut words = vec![u64::MAX; length.div_ceil(64)];
    for index in (0..length).filter(|&index| !bit(index)) {
        if let Some(word) = words.get_mut(index / 64) {
            *word &= !(1 << (63 - index % 64));
        }
    }
    words
}

/// 検査を通ったら、全部の節について全部の操作をする。通ったかを返す
fn use_if_accepted(bits: Vec<u64>, nodes: usize) -> bool {
    if !is_tree(&bits, nodes) {
        return false;
    }
    let ids: Vec<u8> = (0..nodes).map(|index| (index % 3) as u8).collect();
    let louds = Louds::new(bits, &ids);
    for node in 1..nodes {
        let children = louds.child_node_indices(node);
        assert!(children.start > node || children.is_empty(), "{node}");
        assert!(children.end <= nodes, "{node}");
        for char in [0, 1, 2, u8::MAX] {
            let _ = louds.search_char_node_index(node, char);
        }
        let _ = louds.prefix_node_indices_from(node, 0, i64::MAX, i64::MAX);
    }
    let options = vec![vec![0, 1, 2]; 3];
    let _ = louds.prefix_node_indices_with_options(&options, i64::MAX);
    let _ = louds.prefix_node_indices(&[1, 2], 4, 100);
    let _ = MovingTowardPrefixSearchHelper::new(&louds).update(&[1, 2, 0, 1]);
    true
}

#[test]
fn every_accepted_small_pattern_can_be_searched() {
    for nodes in 2..=9 {
        let length = 2 * nodes - 1;
        let accepted = (0..1_u32 << length)
            .filter(|pattern| use_if_accepted(words(length, |i| pattern >> i & 1 == 1), nodes))
            .count();
        // 根のある N-1 節の順序木の数（カタラン数。節 0 は超根）
        let catalan = [1, 1, 2, 5, 14, 42, 132, 429];
        assert_eq!(Some(&accepted), catalan.get(nodes - 2), "{nodes}");
    }
}

/// 複数のワードにまたがる木を作り、ビットを入れ替えて壊したものも試す
#[test]
fn accepted_long_patterns_can_be_searched() {
    let mut seed = 1_u64;
    let mut random = move |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % below
    };
    for round in 0..3_000 {
        let nodes = 2 + random(400);
        // 幅を変えて、節を順に書き出す
        let width = 1 + round % 7;
        let mut bits = vec![true, false];
        let mut declared = 1;
        for node in 1..nodes {
            let mut children = random(width + 1);
            if declared == node && node < nodes - 1 {
                children = children.max(1);
            }
            let children = children.min(nodes - 1 - declared);
            bits.extend(std::iter::repeat_n(true, children));
            bits.push(false);
            declared += children;
        }
        let length = bits.len();
        assert!(
            use_if_accepted(words(length, |i| bits.get(i) == Some(&true)), nodes),
            "{round} {nodes}"
        );
        for _ in 0..1 + round % 3 {
            let (a, b) = (random(length), random(length));
            bits.swap(a, b);
        }
        use_if_accepted(words(length, |i| bits.get(i) == Some(&true)), nodes);
    }
}
