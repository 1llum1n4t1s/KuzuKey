//! `ConversionAlgorithms/Core/FullInputProcessing.swift`

use super::super::kana2kanji::Kana2Kanji;
use super::super::lattice::{DualIndex, Lattice, LatticeDualIndexMap, LatticeNodeArray};
use super::super::lattice_node::{LatticeNode, LatticeNodeRef};
use super::super::registered_node::RegisteredNode;
use crate::PValue;
use crate::dictionary_management::dicdata_store::IndexRange;
use crate::dictionary_management::dicdata_store_state::DicdataStoreState;
use crate::input_management::ComposingText;

impl Kana2Kanji {
    /// `dicdataStore.lookupDicdata(composingText:inputRange:surfaceRange:needTypoCorrection:state:)` を、
    /// ラティスの添字（input 添字・surface 添字）から呼ぶ（元は各関数に同じ形で書いてある）。
    pub(super) fn lookup_dicdata_for_index(
        &mut self,
        input_data: &ComposingText,
        index: DualIndex,
        need_typo_correction: bool,
        state: &mut DicdataStoreState,
    ) -> Vec<LatticeNode> {
        let input_range: Option<IndexRange> = index.input_index().map(|i_index| (i_index, None));
        let surface_range: Option<IndexRange> =
            index.surface_index().map(|s_index| (s_index, None));
        self.dicdata_store.lookup_dicdata(
            input_data,
            input_range.as_ref(),
            surface_range.as_ref(),
            need_typo_correction,
            state,
        )
    }

    /// カナを漢字に変換する関数, 前提はなくかな列が与えられた場合。
    ///
    /// ### 実装状況
    /// (0)多用する変数の宣言。
    ///
    /// (1)まず、追加された一文字に繋がるノードを列挙する。
    ///
    /// (2)次に、計算済みノードから、(1)で求めたノードにつながるようにregisterして、N_bestを求めていく。
    ///
    /// (3)(1)のregisterされた結果をresultノードに追加していく。この際EOSとの連接計算を行っておく。
    ///
    /// (4)ノードをアップデートした上で返却する。
    pub fn kana2lattice_all(
        &mut self,
        input_data: &ComposingText,
        n_best: usize,
        need_typo_correction: bool,
        preprocessed_lattice: Option<Lattice>,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> (LatticeNodeRef, Lattice) {
        let result = LatticeNode::eos_node();
        let input_count = input_data.input().len();
        let surface_count = swift_utils::character_count(input_data.convert_target());
        let index_map = LatticeDualIndexMap::new(input_data);
        let lattice_indices = index_map.indices(input_count, surface_count);
        let lattice = if let Some(preprocessed_lattice) = preprocessed_lattice {
            preprocessed_lattice
        } else {
            let mut raw_nodes: Vec<Vec<LatticeNode>> = Vec::with_capacity(lattice_indices.len());
            for &index in &lattice_indices {
                raw_nodes.push(self.lookup_dicdata_for_index(
                    input_data,
                    index,
                    need_typo_correction,
                    dicdata_store_state,
                ));
            }
            Lattice::with_raw_nodes(input_count, surface_count, raw_nodes)
        };
        // 「i文字目から始まるnodes」に対して
        for (is_head, node_array) in lattice.indexed_nodes(&lattice_indices) {
            // それぞれのnodeに対して
            for node in &node_array {
                let end_index = {
                    let mut guard = node.lock();
                    if guard.prevs.is_empty() {
                        continue;
                    }
                    if self.dicdata_store.should_be_removed(&guard.data) {
                        continue;
                    }
                    // 生起確率を取得する。
                    let w_value: PValue = guard.data.value();
                    let lcid = guard.data.lcid;
                    // valuesを更新する
                    let values: Vec<PValue> = if is_head {
                        guard
                            .prevs
                            .iter()
                            .map(|prev| {
                                prev.total_value()
                                    + w_value
                                    + self.dicdata_store.get_cc_value(prev.data().rcid, lcid)
                            })
                            .collect()
                    } else {
                        guard
                            .prevs
                            .iter()
                            .map(|prev| prev.total_value() + w_value)
                            .collect()
                    };
                    guard.values = values;
                    guard.range.end_index()
                };
                // 後続ノードのindex（正規化する）
                let next_index = index_map.dual_index(end_index);
                // 文字数がcountと等しい場合登録する
                if next_index.surface_index() == Some(surface_count) {
                    self.update_result_node(node, &result);
                } else {
                    self.update_next_nodes(node, &lattice.at(next_index), n_best);
                }
            }
        }
        (result, lattice)
    }

    /// `updateResultNode(with:resultNode:)`
    pub fn update_result_node(&mut self, node: &LatticeNodeRef, result_node: &LatticeNodeRef) {
        let mut node = node.lock();
        for index in 0..node.prevs.len() {
            let value = *super::super::trap::at_ref(&node.values, index)
                + self.dicdata_store.get_eos_value(node.data.rcid);
            let newnode = node.get_registered_node(index, value, None);
            result_node.lock().prevs.push(newnode);
        }
    }

    /// `updateNextNodes(with:nextNodes:nBest:)`: N-Best計算を高速に実行しつつ、遷移先ノードを更新する
    pub fn update_next_nodes(
        &mut self,
        node: &LatticeNodeRef,
        next_nodes: &LatticeNodeArray,
        n_best: usize,
    ) {
        // 後続が無ければ、写し元を作らない
        if next_nodes.iter().next().is_none() {
            return;
        }
        let mut node = node.lock();
        let cc_latter = self.dicdata_store.get_cc_latter(node.data.rcid);
        let values: Vec<PValue> = node.values.clone();
        let role = node.role();
        // prev ごとの経路は先に 1 回だけ作り、挿入するときは得点だけを替える
        let registered: Vec<RegisteredNode> = (0..node.prevs.len())
            .map(|index| node.get_registered_node(index, 0.0, None))
            .collect();
        for nextnode in next_nodes {
            let mut next = nextnode.lock();
            if self
                .dicdata_store
                .should_be_removed_value(next.data.value(), next.word_count())
            {
                continue;
            }
            let next_role = next.role();
            // クラスの連続確率を計算する。
            let cc_value: PValue = cc_latter.get(super::super::trap::to_index(next.data.lcid))
                + self.dicdata_store.get_neighbor_value(role, next_role);
            // nodeの持っている全てのprevnodeに対して
            for (index, &value) in values.iter().enumerate() {
                let template = super::super::trap::at_ref(&registered, index);
                let left = &template.left_words();
                let mut new_value: PValue =
                    cc_value + value + self.dicdata_store.get_affinity_value(left, next_role);
                // 離れた語の得点は減点だけなので、足す前から入らないものは引かない
                if next
                    .prevs
                    .get(n_best.wrapping_sub(1))
                    .is_none_or(|prev| prev.total_value() < new_value)
                {
                    new_value += self.dicdata_store.get_far_value(left, next.homophone());
                }
                // 追加すべきindexを取得する
                let lastindex: usize = next
                    .prevs
                    .iter()
                    .rposition(|prev| prev.total_value() >= new_value)
                    .map_or(0, |position| position + 1);
                if lastindex == n_best {
                    continue;
                }
                let newnode = template.with_total_value(new_value);
                // カウントがオーバーしている場合は除去する
                if next.prevs.len() >= n_best {
                    next.prevs.pop();
                }
                // removeしてからinsertした方が速い (insertはO(N)なので)
                next.prevs.insert(lastindex, newnode);
            }
        }
    }
}
