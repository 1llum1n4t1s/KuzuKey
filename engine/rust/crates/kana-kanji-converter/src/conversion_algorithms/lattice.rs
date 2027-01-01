//! `ConversionAlgorithms/Lattice.swift`
//!
//! `LatticeNode` は Swift では class で、`prefix`・`suffix`・`merge` や前回のラティスと今回のラティスの間で
//! 同じノードを共有し、非 mutating のまま中身を書き換える。Rust では [`LatticeNodeRef`]（共有ハンドル）で
//! 同じ性質を再現する。`Lattice` の `clone` はノードを共有する（深いコピーにしない）。

use std::collections::HashMap;

use super::lattice_node::{LatticeNode, LatticeNodeRef};
use super::registered_node::RegisteredNode;
use super::trap::{at_mut, at_ref, sub};
use crate::input_management::{ComposingCount, ComposingText};

/// `LatticeNodeArray`: 同じ位置から始まるノードの列（input 添字のものと surface 添字のもの）
///
/// ラティスが持つ列を借りるだけで、取り出すたびに複製しない。
#[derive(Clone, Copy, Default)]
pub struct LatticeNodeArray<'a> {
    pub input_indexed_nodes: &'a [LatticeNodeRef],
    pub surface_indexed_nodes: &'a [LatticeNodeRef],
}

impl LatticeNodeArray<'_> {
    /// `makeIterator()`: input 添字のノード、surface 添字のノードの順
    pub fn iter(&self) -> impl Iterator<Item = &LatticeNodeRef> {
        self.input_indexed_nodes
            .iter()
            .chain(self.surface_indexed_nodes.iter())
    }

    /// `Sequence.filter`
    #[must_use]
    pub fn filtered(
        &self,
        mut predicate: impl FnMut(&LatticeNodeRef) -> bool,
    ) -> Vec<LatticeNodeRef> {
        self.iter()
            .filter(|node| predicate(node))
            .cloned()
            .collect()
    }
}

impl<'a> IntoIterator for &LatticeNodeArray<'a> {
    type Item = &'a LatticeNodeRef;
    type IntoIter = std::iter::Chain<
        std::slice::Iter<'a, LatticeNodeRef>,
        std::slice::Iter<'a, LatticeNodeRef>,
    >;

    fn into_iter(self) -> Self::IntoIter {
        self.input_indexed_nodes
            .iter()
            .chain(self.surface_indexed_nodes.iter())
    }
}

/// `LatticeDualIndexMap.DualIndex`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DualIndex {
    InputIndex(usize),
    SurfaceIndex(usize),
    BothIndex {
        input_index: usize,
        surface_index: usize,
    },
}

impl DualIndex {
    /// `inputIndex`
    #[must_use]
    pub fn input_index(self) -> Option<usize> {
        match self {
            Self::InputIndex(index)
            | Self::BothIndex {
                input_index: index, ..
            } => Some(index),
            Self::SurfaceIndex(_) => None,
        }
    }

    /// `surfaceIndex`
    #[must_use]
    pub fn surface_index(self) -> Option<usize> {
        match self {
            Self::InputIndex(_) => None,
            Self::SurfaceIndex(index)
            | Self::BothIndex {
                surface_index: index,
                ..
            } => Some(index),
        }
    }
}

/// `LatticeDualIndexMap`
#[derive(Clone, Debug)]
pub struct LatticeDualIndexMap {
    input_index_to_surface_index_map: HashMap<usize, usize>,
    surface_index_to_input_index_map: HashMap<usize, usize>,
    is_identity: bool,
}

impl LatticeDualIndexMap {
    /// `init(_:)`
    ///
    /// 元は `Dictionary(inputToSurface.map { ($0.value, $0.key) }, uniquingKeysWith: { first, _ in first })`。
    /// 同じ surface 添字に複数の input 添字が対応するとき、どれが残るかは元ではハッシュ順（実行ごとに変わる）。
    /// Rust は input 添字の昇順で最初のものを残す（ADR-010: 決まった順に固定する）。
    #[must_use]
    pub fn new(composing_text: &ComposingText) -> Self {
        if composing_text.has_identity_input_surface_index_mapping() {
            return Self {
                input_index_to_surface_index_map: HashMap::new(),
                surface_index_to_input_index_map: HashMap::new(),
                is_identity: true,
            };
        }
        let input_to_surface = composing_text.input_index_to_surface_index_map();
        let mut pairs: Vec<(usize, usize)> =
            input_to_surface.iter().map(|(&k, &v)| (k, v)).collect();
        pairs.sort_unstable_by_key(|&(input, _)| input);
        let mut surface_to_input: HashMap<usize, usize> = HashMap::new();
        for (input, surface) in pairs {
            surface_to_input.entry(surface).or_insert(input);
        }
        Self {
            input_index_to_surface_index_map: input_to_surface,
            surface_index_to_input_index_map: surface_to_input,
            is_identity: false,
        }
    }

    /// `dualIndex(for:)`
    #[must_use]
    pub fn dual_index(&self, lattice_index: LatticeIndex) -> DualIndex {
        if self.is_identity {
            return match lattice_index {
                LatticeIndex::Input(index) | LatticeIndex::Surface(index) => DualIndex::BothIndex {
                    input_index: index,
                    surface_index: index,
                },
            };
        }
        match lattice_index {
            LatticeIndex::Input(i_index) => {
                if let Some(&s_index) = self.input_index_to_surface_index_map.get(&i_index) {
                    DualIndex::BothIndex {
                        input_index: i_index,
                        surface_index: s_index,
                    }
                } else {
                    DualIndex::InputIndex(i_index)
                }
            }
            LatticeIndex::Surface(s_index) => {
                if let Some(&i_index) = self.surface_index_to_input_index_map.get(&s_index) {
                    DualIndex::BothIndex {
                        input_index: i_index,
                        surface_index: s_index,
                    }
                } else {
                    DualIndex::SurfaceIndex(s_index)
                }
            }
        }
    }

    /// `indices(inputCount:surfaceCount:)`
    #[must_use]
    pub fn indices(&self, input_count: usize, surface_count: usize) -> Vec<DualIndex> {
        if self.is_identity {
            return (0..input_count.min(surface_count))
                .map(|index| DualIndex::BothIndex {
                    input_index: index,
                    surface_index: index,
                })
                .collect();
        }
        let mut indices: Vec<DualIndex> = Vec::new();
        let mut s_index_pointer: usize = 0;
        for i in 0..input_count {
            if let Some(&s_index) = self.input_index_to_surface_index_map.get(&i) {
                for j in s_index_pointer.min(s_index)..s_index {
                    indices.push(DualIndex::SurfaceIndex(j));
                }
                if s_index_pointer <= s_index && s_index < surface_count {
                    indices.push(DualIndex::BothIndex {
                        input_index: i,
                        surface_index: s_index,
                    });
                } else {
                    indices.push(DualIndex::InputIndex(i));
                }
                s_index_pointer = s_index + 1;
            } else {
                indices.push(DualIndex::InputIndex(i));
            }
        }
        for j in surface_count.min(s_index_pointer)..surface_count {
            indices.push(DualIndex::SurfaceIndex(j));
        }
        indices
    }
}

/// `Lattice`
#[derive(Clone, Default)]
pub struct Lattice {
    input_indexed_nodes: Vec<Vec<LatticeNodeRef>>,
    surface_indexed_nodes: Vec<Vec<LatticeNodeRef>>,
}

impl Lattice {
    /// `init()`
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `init(inputCount:surfaceCount:rawNodes:)`
    ///
    /// `raw_nodes` の各要素の先頭のノードの開始位置で、input 添字か surface 添字かと位置を決める。
    /// 範囲外の位置は元と同じく停止する。
    #[must_use]
    pub fn with_raw_nodes<N: Into<LatticeNodeRef>>(
        input_count: usize,
        surface_count: usize,
        raw_nodes: Vec<Vec<N>>,
    ) -> Self {
        let mut lattice = Self {
            input_indexed_nodes: vec![Vec::new(); input_count],
            surface_indexed_nodes: vec![Vec::new(); surface_count],
        };
        for nodes in raw_nodes {
            let nodes: Vec<LatticeNodeRef> = nodes.into_iter().map(Into::into).collect();
            let Some(first) = nodes.first() else {
                continue;
            };
            let start = first.lock().range.start_index();
            match start {
                LatticeIndex::Surface(i) => {
                    at_mut(&mut lattice.surface_indexed_nodes, i).extend(nodes);
                }
                LatticeIndex::Input(i) => {
                    at_mut(&mut lattice.input_indexed_nodes, i).extend(nodes);
                }
            }
        }
        lattice
    }

    /// `prefix(inputCount:surfaceCount:)`: 先頭の `input_count`・`surface_count` 個の位置のノードのうち、
    /// 終端がそれ以内のものだけを残す。
    #[must_use]
    pub fn prefix(&self, input_count: usize, surface_count: usize) -> Self {
        let filter = |node: &LatticeNodeRef| match node.lock().range.end_index() {
            LatticeIndex::Input(value) => value <= input_count,
            LatticeIndex::Surface(value) => value <= surface_count,
        };
        let new_input_indexed_nodes = self
            .input_indexed_nodes
            .iter()
            .take(input_count)
            .map(|nodes| nodes.iter().filter(|node| filter(node)).cloned().collect())
            .collect();
        let new_surface_indexed_nodes = self
            .surface_indexed_nodes
            .iter()
            .take(surface_count)
            .map(|nodes| nodes.iter().filter(|node| filter(node)).cloned().collect())
            .collect();
        Self {
            input_indexed_nodes: new_input_indexed_nodes,
            surface_indexed_nodes: new_surface_indexed_nodes,
        }
    }

    /// `suffix(inputCount:surfaceCount:)`
    #[must_use]
    pub fn suffix(&self, input_count: usize, surface_count: usize) -> Self {
        fn suffix_of(nodes: &[Vec<LatticeNodeRef>], count: usize) -> Vec<Vec<LatticeNodeRef>> {
            let start = nodes.len().saturating_sub(count);
            nodes.get(start..).unwrap_or_default().to_vec()
        }
        Self {
            input_indexed_nodes: suffix_of(&self.input_indexed_nodes, input_count),
            surface_indexed_nodes: suffix_of(&self.surface_indexed_nodes, surface_count),
        }
    }

    /// `predicate` を満たすノードだけの写し。ノードは元と共有する（本家に無い。ADR-068）
    #[must_use]
    pub fn filtered(&self, mut predicate: impl FnMut(&LatticeNodeRef) -> bool) -> Self {
        let mut filter = |nodes: &Vec<LatticeNodeRef>| {
            nodes
                .iter()
                .filter(|node| predicate(node))
                .cloned()
                .collect()
        };
        Self {
            input_indexed_nodes: self.input_indexed_nodes.iter().map(&mut filter).collect(),
            surface_indexed_nodes: self.surface_indexed_nodes.iter().map(&mut filter).collect(),
        }
    }

    /// `merge(_:)`
    pub fn merge(&mut self, lattice: &Self) {
        fn merge_into(target: &mut Vec<Vec<LatticeNodeRef>>, source: &[Vec<LatticeNodeRef>]) {
            for (index, node_array) in source.iter().enumerate() {
                if let Some(array) = target.get_mut(index) {
                    array.extend(node_array.iter().cloned());
                }
            }
            if target.len() < source.len() {
                let end = target.len();
                for node_array in sub(source, end..source.len()) {
                    target.push(node_array.clone());
                }
            }
        }
        merge_into(&mut self.input_indexed_nodes, &lattice.input_indexed_nodes);
        merge_into(
            &mut self.surface_indexed_nodes,
            &lattice.surface_indexed_nodes,
        );
    }

    /// `resetNodeStates()`: 探索で変化した状態をすべて削除する。ノードは共有されているので、
    /// このラティスから切り出した他のラティスのノードも同じく初期化される。
    pub fn reset_node_states(&self) {
        for nodes in self
            .input_indexed_nodes
            .iter()
            .chain(self.surface_indexed_nodes.iter())
        {
            for node in nodes {
                let mut node = node.lock();
                node.prevs.clear();
                node.values.clear();
                if node.range.start_index().is_zero() {
                    node.prevs.push(RegisteredNode::bos_node());
                }
            }
        }
    }

    /// `subscript(index:)`（添字が範囲外なら停止する）
    #[must_use]
    pub fn at(&self, index: DualIndex) -> LatticeNodeArray<'_> {
        let i_nodes: &[LatticeNodeRef] = index
            .input_index()
            .map_or(&[], |i_index| at_ref(&self.input_indexed_nodes, i_index));
        let s_nodes: &[LatticeNodeRef] = index
            .surface_index()
            .map_or(&[], |s_index| at_ref(&self.surface_indexed_nodes, s_index));
        LatticeNodeArray {
            input_indexed_nodes: i_nodes,
            surface_indexed_nodes: s_nodes,
        }
    }

    /// `indexedNodes(indices:)`: `(isHead, nodes)`。`isHead` は input も surface も添字が 0 のとき（片方だけ 0 なら偽）。
    pub fn indexed_nodes<'a>(
        &'a self,
        indices: &'a [DualIndex],
    ) -> impl Iterator<Item = (bool, LatticeNodeArray<'a>)> + 'a {
        indices.iter().map(|&index| {
            (
                index.input_index() == Some(0) && index.surface_index() == Some(0),
                self.at(index),
            )
        })
    }

    /// `makeIterator()`: surface 添字の位置を先頭から全部、続けて input 添字の位置を先頭から全部。
    pub fn iter(&self) -> impl Iterator<Item = LatticeNodeArray<'_>> + '_ {
        let surface = self
            .surface_indexed_nodes
            .iter()
            .map(|nodes| LatticeNodeArray {
                input_indexed_nodes: &[],
                surface_indexed_nodes: nodes,
            });
        let input = self
            .input_indexed_nodes
            .iter()
            .map(|nodes| LatticeNodeArray {
                input_indexed_nodes: nodes,
                surface_indexed_nodes: &[],
            });
        surface.chain(input)
    }

    /// `isEmpty`
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.input_indexed_nodes.is_empty() && self.surface_indexed_nodes.is_empty()
    }
}

impl From<LatticeNode> for LatticeNodeRef {
    fn from(node: LatticeNode) -> Self {
        Self::new(node)
    }
}

/// `Lattice.LatticeIndex`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LatticeIndex {
    Surface(usize),
    Input(usize),
}

impl LatticeIndex {
    /// `isZero`
    #[must_use]
    pub fn is_zero(self) -> bool {
        self == Self::Surface(0) || self == Self::Input(0)
    }
}

/// `Lattice.LatticeRange`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LatticeRange {
    Surface { from: isize, to: isize },
    Input { from: isize, to: isize },
}

/// 添字として使う位置。元の `Int` が負のとき、添字に使った所で停止する。
#[expect(clippy::expect_used, reason = "Swift の配列は負の添字で停止する")]
fn index_of(value: isize) -> usize {
    // INFALLIBLE: 元は負の添字で配列アクセスが停止する。
    usize::try_from(value).expect("negative lattice index")
}

impl LatticeRange {
    /// `static var zero`
    #[must_use]
    pub const fn zero() -> Self {
        Self::Input { from: 0, to: 0 }
    }

    /// `count`
    #[must_use]
    pub fn count(self) -> ComposingCount {
        match self {
            Self::Surface { from, to } => ComposingCount::SurfaceCount(to - from),
            Self::Input { from, to } => ComposingCount::InputCount(to - from),
        }
    }

    /// `startIndex`
    #[must_use]
    pub fn start_index(self) -> LatticeIndex {
        match self {
            Self::Surface { from, .. } => LatticeIndex::Surface(index_of(from)),
            Self::Input { from, .. } => LatticeIndex::Input(index_of(from)),
        }
    }

    /// `endIndex`
    #[must_use]
    pub fn end_index(self) -> LatticeIndex {
        match self {
            Self::Surface { to, .. } => LatticeIndex::Surface(index_of(to)),
            Self::Input { to, .. } => LatticeIndex::Input(index_of(to)),
        }
    }

    /// `offseted(inputOffset:surfaceOffset:)`
    ///
    /// 元と同じく、負の位置も持てる（添字として使うとき、`start_index`・`end_index` で停止する）。
    #[must_use]
    pub fn offseted(self, input_offset: isize, surface_offset: isize) -> Self {
        match self {
            Self::Surface { from, to } => Self::Surface {
                from: from + surface_offset,
                to: to + surface_offset,
            },
            Self::Input { from, to } => Self::Input {
                from: from + input_offset,
                to: to + input_offset,
            },
        }
    }
}
