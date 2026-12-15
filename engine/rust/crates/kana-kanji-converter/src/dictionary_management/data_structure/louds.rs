//! `DataStructure/LOUDS.swift`: LOUDS（辞書の木を表す簡潔データ構造）の検索。

use std::ops::Range;

use super::trap::{at, at_mut, make_range, sub, to_index, to_u32};

/// 1 ワードのビット数（`unit`）。
const UNIT: usize = 64;
/// `uExp`（`unit` = 2^6）。
const U_EXP: u32 = 6;

/// Swift の `x << k`（スマートシフト）: `k` がビット幅以上なら 0 になる。
fn smart_shl(x: u64, k: usize) -> u64 {
    u32::try_from(k)
        .ok()
        .and_then(|k| x.checked_shl(k))
        .unwrap_or(0)
}

/// `(~(byte << k)).leadingZeroBitCount`
fn leading_zeros_of_inverted_shift(byte: u64, k: usize) -> usize {
    (!smart_shl(byte, k)).leading_zeros() as usize
}

/// `struct LOUDS`
#[derive(Clone, Debug)]
pub struct Louds {
    bits: Vec<u64>,
    /// index を並べて flatten した配列。
    flat_char2node_indices: Vec<u32>,
    /// 256 個の値（累積和）。`flat_char2node_indices[index[char - 1]..index[char]]` が `nodeIndices`。
    flat_char2node_indices_index: Vec<u32>,
    /// 0 の数（1 の数ではない）。
    rank_large: Vec<u32>,
}

impl Louds {
    /// `init(bytes:nodeIndex2ID:)`
    #[must_use]
    pub fn new(bytes: Vec<u64>, node_index2id: &[u8]) -> Self {
        // どの char がどれだけの長さの nodeIndices を持つかを数え、累積和にする。
        let mut index_counts = [0usize; 256];
        for &value in node_index2id {
            *at_mut(&mut index_counts, usize::from(value)) += 1;
        }
        for i in 1..256 {
            let sum = at(&index_counts, i - 1) + at(&index_counts, i);
            *at_mut(&mut index_counts, i) = sum;
        }
        // 開始位置は index_counts で分かるので、もう一度 counts を数えながら index を入れていく。
        let mut counts = [0usize; 256];
        let mut flat_char2node_indices = vec![0u32; node_index2id.len()];
        for (i, &value) in node_index2id.iter().enumerate() {
            let value = usize::from(value);
            let position = if value == 0 {
                at(&counts, value)
            } else {
                at(&index_counts, value - 1) + at(&counts, value)
            };
            *at_mut(&mut flat_char2node_indices, position) = to_u32(i);
            *at_mut(&mut counts, value) += 1;
        }
        let flat_char2node_indices_index = index_counts.iter().map(|&n| to_u32(n)).collect();

        let mut rank_large = vec![0u32; bytes.len() + 1];
        for (i, byte) in bytes.iter().enumerate() {
            // UInt32(unit &- nonzeroBitCount) は 0...64 で収まる。`&+` なので折り返す。
            let zeros = (UNIT as u32).wrapping_sub(byte.count_ones());
            let next = at(&rank_large, i).wrapping_add(zeros);
            *at_mut(&mut rank_large, i + 1) = next;
        }
        Self {
            bits: bytes,
            flat_char2node_indices,
            flat_char2node_indices_index,
            rank_large,
        }
    }

    /// `parentNodeIndex` 個の 0 を探索し、その次から 1 個増えるまでの Index を返す。
    #[must_use]
    pub fn child_node_indices(&self, parent_node_index: usize) -> Range<usize> {
        // 探索パート①: startIndex が含まれる bits の index `i` を二分探索で探す。
        let parent = parent_node_index as i64;
        let mut left = (parent_node_index >> U_EXP) as i64;
        let mut right = (self.rank_large.len() - 1) as i64;
        while left <= right {
            let mid = (left + right) / 2;
            if i64::from(at(&self.rank_large, to_index(mid))) >= parent {
                right = mid - 1;
            } else {
                left = mid + 1;
            }
        }
        if to_index(left) == self.rank_large.len() {
            return 0..0;
        }
        // left == 0（parentNodeIndex == 0）の `left - 1` は Swift でも範囲外の添字になる。
        let i = to_index(left - 1);
        // 探索パート②: parentNodeIndex 番目の 0 の位置 `k` を見つける。
        let byte = at(&self.bits, i);
        let mut k: usize = 0;
        let remaining = parent - i64::from(at(&self.rank_large, i));
        // Swift の `0 ..< n` は n < 0 で停止する。
        let remaining = to_index(remaining);
        for _ in 0..remaining {
            k = leading_zeros_of_inverted_shift(byte, k) + k + 1;
        }
        let start = ((i as i64) << U_EXP) + k as i64 - parent + 1;
        // ちょうど parentNodeIndex 個の 0 が i 番目にあるかどうか。
        if i64::from(at(&self.rank_large, i + 1)) == parent {
            let mut j = i + 1;
            while at(&self.bits, j) == u64::MAX {
                j += 1;
            }
            // 最初の 0 を探す。反転して先頭から 0 の数を数える。
            let byte2 = at(&self.bits, j);
            let a = (!byte2).leading_zeros() as usize % UNIT;
            let end = ((j as i64) << U_EXP) + a as i64 - parent + 1;
            make_range(start, end)
        } else {
            // k 番目以降の初めての 0 を発見する。
            let a = (leading_zeros_of_inverted_shift(byte, k) + k) % UNIT;
            let end = ((i as i64) << U_EXP) + a as i64 - parent + 1;
            make_range(start, end)
        }
    }

    /// `charIndex` を取得する。
    #[must_use]
    pub fn search_char_node_index(&self, parent_node_index: usize, char: u8) -> Option<usize> {
        // char2nodeIndices には単調増加性があるので二分探索が成立する。
        let child = self.child_node_indices(parent_node_index);
        let index = &self.flat_char2node_indices_index;
        let range_end = at(index, usize::from(char)) as usize;
        let range_start = if char == 0 {
            0
        } else {
            at(index, usize::from(char - 1)) as usize
        };
        let node_indices = sub(&self.flat_char2node_indices, range_start..range_end);
        let child_start = to_u32(child.start);
        let child_end = to_u32(child.end);

        let mut left = 0usize;
        let mut right = node_indices.len();
        while left < right {
            let mid = (left + right) >> 1;
            if child_start <= at(node_indices, mid) {
                right = mid;
            } else {
                left = mid + 1;
            }
        }
        if left < node_indices.len()
            && child_start <= at(node_indices, left)
            && at(node_indices, left) < child_end
        {
            Some(at(node_indices, left) as usize)
        } else {
            None
        }
    }

    /// 完全一致検索を実行する。
    ///
    /// - `chars`: CharID に変換した文字列。
    /// - 戻り値: 対応する loudstxt3 ファイル内のインデックス。
    #[must_use]
    pub fn search_node_index(&self, chars: &[u8]) -> Option<usize> {
        let mut index = 1;
        for &char in chars {
            index = self.search_char_node_index(index, char)?;
        }
        Some(index)
    }

    /// `prefixNodeIndices(nodeIndex:depth:maxDepth:maxCount:)`
    #[must_use]
    pub fn prefix_node_indices_from(
        &self,
        node_index: usize,
        depth: i64,
        max_depth: i64,
        max_count: i64,
    ) -> Vec<usize> {
        let children = self.child_node_indices(node_index);
        let mut child_node_indices: Vec<usize> = children.clone().collect();
        if depth == max_depth {
            return child_node_indices;
        }
        // `for index in childNodeIndices` は最初の配列の写しを巡る（途中で足した分は巡らない）。
        // 最初の範囲そのものを巡れば同じ（`Range` は軽い値）。
        for index in children {
            if child_node_indices.len() as i64 > max_count {
                break;
            }
            let rest = max_count - child_node_indices.len() as i64;
            let more = self.prefix_node_indices_from(index, depth + 1, max_depth, rest);
            child_node_indices.extend(more);
        }
        child_node_indices
    }

    /// 各位置で許容する文字 ID を指定して検索する。存在する枝だけを辿る。
    #[must_use]
    pub fn prefix_node_indices_with_options(
        &self,
        char_options: &[Vec<u8>],
        max_count: i64,
    ) -> Vec<usize> {
        if max_count <= 0 {
            return Vec::new();
        }
        let max_count_usize = to_index(max_count);
        let mut matching_nodes: Vec<usize> = vec![1];
        for options in char_options {
            matching_nodes = matching_nodes
                .iter()
                .flat_map(|&parent| {
                    options
                        .iter()
                        .filter_map(move |&char| self.search_char_node_index(parent, char))
                })
                .collect();
            if matching_nodes.is_empty() {
                return Vec::new();
            }
        }
        // 完全一致するノードを優先して確保した上で、その子孫も返す。
        let mut result: Vec<usize> = matching_nodes
            .iter()
            .copied()
            .take(max_count_usize)
            .collect();
        for &node in &matching_nodes {
            if result.len() >= max_count_usize {
                break;
            }
            let rest = max_count_usize - result.len();
            let descendants = self.prefix_node_indices_from(node, 0, i64::MAX, rest as i64);
            result.extend(descendants.into_iter().take(rest));
        }
        result
    }

    /// 前方一致検索を実行する。
    ///
    /// 「しかい」を入力した場合、そこから先の「しかいし」「しかいしゃ」「しかいいん」なども探す。
    /// - `chars`: CharID に変換した文字列。
    /// - `max_depth`: 先に進む深さの最大値。
    /// - 戻り値: 対応する loudstxt3 ファイル内のインデックスのリスト。
    #[must_use]
    pub fn prefix_node_indices(&self, chars: &[u8], max_depth: i64, max_count: i64) -> Vec<usize> {
        let Some(node_index) = self.search_node_index(chars) else {
            return Vec::new();
        };
        self.prefix_node_indices_from(node_index, 0, max_depth, max_count)
    }
}

/// `struct MovingTowardPrefixSearchHelper`
#[derive(Debug)]
pub struct MovingTowardPrefixSearchHelper<'a> {
    louds: &'a Louds,
    /// 最終出力となる `(depth, index)`。
    pub indices: Vec<(usize, usize)>,
    /// 現在の探索結果を保存しておく `(nodeIndex, char)`。
    pub stack: Vec<(usize, u8)>,
}

impl<'a> MovingTowardPrefixSearchHelper<'a> {
    #[must_use]
    pub const fn new(louds: &'a Louds) -> Self {
        Self {
            louds,
            indices: Vec::new(),
            stack: Vec::new(),
        }
    }

    /// `indicesInDepth(depth:)`
    #[must_use]
    pub fn indices_in_depth(&self, depth: Range<usize>) -> Vec<usize> {
        self.indices
            .iter()
            .filter(|(d, _)| depth.contains(d))
            .map(|&(_, index)| index)
            .collect()
    }

    /// `target` を用いて更新する。
    ///
    /// - `target`: 検索対象の `CharID` の列。
    /// - 戻り値: `updated` はこれによって `indices` の更新があったかどうか。
    ///   `available_max_index` はアクセスに成功した最大インデックス。
    pub fn update(&mut self, target: &[u8]) -> (bool, usize) {
        let mut updated = false;
        let mut available_max_index = 0;
        for (i, &char) in target.iter().enumerate() {
            if let Some(&(_, stack_char)) = self.stack.get(i) {
                if stack_char == char {
                    // すでに探索済み
                    available_max_index = i;
                    continue;
                }
                // 異なる文字が見つかったら、その時点でそこから先の stack を破棄
                self.stack.truncate(i);
            }
            // ここに到達する場合、stack[i] は存在しない。
            debug_assert!(
                i >= self.stack.len(),
                "stack[{i}] must not exist for logical reason."
            );
            // 直前の stack を取り出し、その nodeIndex から次の char を探索する
            let parent = self.stack.last().map_or(1, |&(node_index, _)| node_index);
            if let Some(node_index) = self.louds.search_char_node_index(parent, char) {
                self.indices.push((i, node_index));
                updated = true;
                available_max_index = i;
                self.stack.push((node_index, char));
            } else {
                // 見つからなかった場合、打ち切る
                break;
            }
        }
        (updated, available_max_index)
    }
}
