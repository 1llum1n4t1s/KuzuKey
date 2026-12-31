//! `ConversionAlgorithms/Core/SuffixReplacementProcessing.swift`

use super::super::kana2kanji::Kana2Kanji;
use super::super::lattice::{Lattice, LatticeDualIndexMap, LatticeIndex};
use super::super::lattice_node::{LatticeNode, LatticeNodeRef};
use crate::PValue;
use crate::dictionary_management::dicdata_store::IndexRange;
use crate::dictionary_management::dicdata_store_state::DicdataStoreState;
use crate::input_management::ComposingText;
use crate::input_management::composing_text::DifferenceSuffix;

impl Kana2Kanji {
    /// カナを漢字に変換する関数, 最後の一文字が変わった場合。
    ///
    /// ### 実装状況
    /// (0)多用する変数の宣言。
    ///
    /// (1)まず、変更前の一文字につながるノードを全て削除する。
    ///
    /// (2)次に、変更後の一文字につながるノードを全て列挙する。
    ///
    /// (3)(1)を解析して(2)にregisterしていく。
    ///
    /// (4)registerされた結果をresultノードに追加していく。
    ///
    /// (5)ノードをアップデートした上で返却する。
    ///
    /// `previous_result` は `(inputData, lattice)`。
    pub fn kana2lattice_changed(
        &mut self,
        input_data: &ComposingText,
        n_best: usize,
        counts: DifferenceSuffix,
        previous_result: (&ComposingText, &Lattice),
        need_typo_correction: bool,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> (LatticeNodeRef, Lattice) {
        let input_count = input_data.input().len();
        let surface_count = swift_utils::character_count(input_data.convert_target());
        let common_input_count = previous_result.0.input().len() - counts.deleted_input;
        let common_surface_count = swift_utils::character_count(previous_result.0.convert_target())
            - counts.deleted_surface;

        let index_map = LatticeDualIndexMap::new(input_data);
        let lattice_indices = index_map.indices(input_count, surface_count);
        let mut lattice = previous_result
            .1
            .prefix(common_input_count, common_surface_count);

        let mut terminal_nodes = Lattice::with_raw_nodes(
            input_count,
            surface_count,
            lattice
                .iter()
                .map(|node_array| {
                    node_array.filtered(|node| {
                        let end_index = node.lock().range.end_index();
                        end_index == LatticeIndex::Input(input_count)
                            || end_index == LatticeIndex::Surface(surface_count)
                    })
                })
                .collect::<Vec<_>>(),
        );
        if !(counts.added_input == 0 && counts.added_surface == 0) {
            let maxlength = self.dicdata_store.maxlength;
            let first_input = (common_input_count + 1).saturating_sub(maxlength);
            let first_surface = (common_surface_count + 1).saturating_sub(maxlength);
            let mut raw_nodes: Vec<Vec<LatticeNode>> = Vec::with_capacity(lattice_indices.len());
            for &index in &lattice_indices {
                let input_range: Option<IndexRange> = match index.input_index() {
                    Some(i_index)
                        if i_index >= first_input
                            && common_input_count.max(i_index) < input_count =>
                    {
                        Some((i_index, Some(common_input_count.max(i_index)..input_count)))
                    }
                    _ => None,
                };
                let surface_range: Option<IndexRange> = match index.surface_index() {
                    Some(s_index)
                        if s_index >= first_surface
                            && common_surface_count.max(s_index) < surface_count =>
                    {
                        Some((
                            s_index,
                            Some(common_surface_count.max(s_index)..surface_count),
                        ))
                    }
                    _ => None,
                };
                raw_nodes.push(self.dicdata_store.lookup_dicdata(
                    input_data,
                    input_range.as_ref(),
                    surface_range.as_ref(),
                    need_typo_correction,
                    dicdata_store_state,
                ));
            }
            let added_nodes = Lattice::with_raw_nodes(input_count, surface_count, raw_nodes);
            for node_array in lattice.iter() {
                for node in &node_array {
                    let end_index = {
                        let guard = node.lock();
                        if guard.prevs.is_empty() {
                            continue;
                        }
                        if self.dicdata_store.should_be_removed_node(&guard) {
                            continue;
                        }
                        guard.range.end_index()
                    };
                    let next_index = index_map.dual_index(end_index);
                    if next_index.surface_index() != Some(surface_count) {
                        self.update_next_nodes(node, &added_nodes.at(next_index), n_best);
                    }
                }
            }
            lattice.merge(&added_nodes);
            terminal_nodes.merge(&added_nodes);
        }

        let result = LatticeNode::eos_node();

        for (i, nodes) in terminal_nodes.iter().enumerate() {
            for node in &nodes {
                let end_index = {
                    let mut guard = node.lock();
                    if guard.prevs.is_empty() {
                        continue;
                    }
                    if self.dicdata_store.should_be_removed_node(&guard) {
                        continue;
                    }
                    let w_value: PValue = guard.data.value();
                    let lcid = guard.data.lcid;
                    let values: Vec<PValue> = if i == 0 {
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
                let next_index = index_map.dual_index(end_index);
                if next_index.surface_index() == Some(surface_count) {
                    self.update_result_node(node, &result);
                } else {
                    self.update_next_nodes(node, &terminal_nodes.at(next_index), n_best);
                }
            }
        }
        (result, lattice)
    }
}
