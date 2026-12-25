//! `ConversionAlgorithms/Core/UnchangedInputProcessing.swift`

use super::super::kana2kanji::Kana2Kanji;
use super::super::lattice::{Lattice, LatticeIndex};
use super::super::lattice_node::{LatticeNode, LatticeNodeRef};
use crate::input_management::ComposingText;

impl Kana2Kanji {
    /// カナを漢字に変換する関数, キャッシュから単に復元する。
    ///
    /// ### 実装方法
    /// (1)まず、計算済みノードを捜査して、新しい文末につながるものをresultにregisterしていく。
    ///   N_bestの計算は既にやってあるので不要。
    ///
    /// (2)次に、返却用ノードを計算する。
    ///
    /// `previous_result` は `(inputData, lattice)`。
    #[must_use]
    pub fn kana2lattice_no_change(
        &mut self,
        _n_best: usize,
        previous_result: (&ComposingText, &Lattice),
    ) -> (LatticeNodeRef, Lattice) {
        let input_count = previous_result.0.input().len();
        let surface_count = swift_utils::characters(previous_result.0.convert_target()).len();
        // (1)
        let result = LatticeNode::eos_node();

        for node_array in previous_result.1.iter() {
            for node in &node_array {
                {
                    let guard = node.lock();
                    let end_index = guard.range.end_index();
                    if end_index != LatticeIndex::Input(input_count)
                        && end_index != LatticeIndex::Surface(surface_count)
                    {
                        continue;
                    }
                    if guard.prevs.is_empty() {
                        continue;
                    }
                    if self.dicdata_store.should_be_removed_node(&guard) {
                        continue;
                    }
                }
                self.update_result_node(node, &result);
            }
        }

        // (2)
        (result, previous_result.1.clone())
    }
}
