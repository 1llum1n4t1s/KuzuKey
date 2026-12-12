//! `ConversionAlgorithms/Core/PrefixCompletionProcessing.swift`

use super::super::kana2kanji::Kana2Kanji;
use super::super::lattice::{Lattice, LatticeDualIndexMap};
use super::super::lattice_node::{LatticeNode, LatticeNodeRef};
use super::super::registered_node::RegisteredNode;
use crate::PValue;
use crate::converter_api::Candidate;
use crate::input_management::ComposingText;

impl Kana2Kanji {
    /// カナを漢字に変換する関数, 部分的に確定した後の場合。
    ///
    /// ### 実装方法
    /// (1)まず、計算済みnodeの確定分以降を取り出し、registeredにcompletedDataの値を反映したBOSにする。
    ///
    /// (2)次に、再度計算して良い候補を得る。
    ///
    /// `previous_result` は `(inputData, lattice)`。
    pub fn kana2lattice_after_complete(
        &mut self,
        input_data: &ComposingText,
        completed_data: &Candidate,
        n_best: usize,
        previous_result: (&ComposingText, &Lattice),
        _need_typo_correction: bool,
    ) -> (LatticeNodeRef, Lattice) {
        let input_count = input_data.input().len();
        let surface_count = swift_utils::characters(input_data.convert_target()).len();
        // TODO（元のコメント）: 実際にはもっとチェックが必要。具体的には、input/convertTarget両方のsuffixが一致する必要がある
        let converted_input_count = previous_result.0.input().len() as isize - input_count as isize;
        let converted_surface_count = swift_utils::characters(previous_result.0.convert_target())
            .len() as isize
            - surface_count as isize;
        // (1)
        let start = RegisteredNode::from_last_candidate(completed_data);
        let index_map = LatticeDualIndexMap::new(input_data);
        let lattice_indices = index_map.indices(input_count, surface_count);
        let lattice = previous_result.1.suffix(input_count, surface_count);
        for (is_head, node_array) in lattice.indexed_nodes(&lattice_indices) {
            let prevs: Vec<RegisteredNode> = if is_head {
                vec![start.clone()]
            } else {
                Vec::new()
            };
            for node in &node_array {
                let mut node = node.lock();
                node.prevs.clone_from(&prevs);
                // inputRangeを確定した部分のカウント分ずらす
                node.range = node
                    .range
                    .offseted(-converted_input_count, -converted_surface_count);
            }
        }
        // (2)
        let result = LatticeNode::eos_node();

        for (is_head, node_array) in lattice.indexed_nodes(&lattice_indices) {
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
                // 変換した文字数
                let next_index = index_map.dual_index(end_index);
                if next_index.input_index() == Some(input_count)
                    || next_index.surface_index() == Some(surface_count)
                {
                    Self::update_result_node(node, &result);
                } else {
                    self.update_next_nodes(node, &lattice.at(next_index), n_best);
                }
            }
        }
        (result, lattice)
    }
}
