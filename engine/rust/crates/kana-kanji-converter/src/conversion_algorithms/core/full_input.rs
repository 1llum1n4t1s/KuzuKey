use super::super::kana2kanji::Kana2Kanji;
use super::super::lattice::{DualIndex, Lattice, LatticeDualIndexMap, LatticeNodeArray};
use super::super::lattice_node::{LatticeNode, LatticeNodeRef};
use super::super::registered_node::RegisteredNode;
use super::arrivals::Arrivals;
use crate::PValue;
use crate::dictionary_management::dicdata_store::IndexRange;
use crate::dictionary_management::dicdata_store_state::DicdataStoreState;
use crate::input_management::ComposingText;

impl Kana2Kanji {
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

    pub fn kana2lattice_all(
        &mut self,
        input_data: &ComposingText,
        n_best: usize,
        need_typo_correction: bool,
        preprocessed_lattice: Option<Lattice>,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> (LatticeNodeRef, Lattice) {
        let lattice = preprocessed_lattice.unwrap_or_else(|| {
            self.look_up_lattice(input_data, need_typo_correction, dicdata_store_state)
        });
        self.load_connections(&lattice);
        let result = self.search_lattice(input_data, n_best, &lattice);
        (result, lattice)
    }

    pub(crate) fn look_up_lattice(
        &mut self,
        input_data: &ComposingText,
        need_typo_correction: bool,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Lattice {
        let input_count = input_data.input().len();
        let surface_count = swift_utils::character_count(input_data.convert_target());
        let index_map = LatticeDualIndexMap::new(input_data);
        let lattice_indices = index_map.indices(input_count, surface_count);
        let raw_nodes: Vec<Vec<LatticeNode>> = lattice_indices
            .iter()
            .map(|&index| {
                self.lookup_dicdata_for_index(
                    input_data,
                    index,
                    need_typo_correction,
                    dicdata_store_state,
                )
            })
            .collect();
        Lattice::with_raw_nodes(input_count, surface_count, raw_nodes)
    }

    pub(crate) fn load_connections(&mut self, lattice: &Lattice) {
        for node in lattice.iter().flat_map(|nodes| (&nodes).into_iter()) {
            let node = node.lock();
            self.dicdata_store.load_connection(node.data.rcid);
            for prev in &node.prevs {
                self.dicdata_store.load_connection(prev.data().rcid);
            }
        }
    }

    pub(crate) fn search_lattice(
        &self,
        input_data: &ComposingText,
        n_best: usize,
        lattice: &Lattice,
    ) -> LatticeNodeRef {
        let result = LatticeNode::eos_node();
        let input_count = input_data.input().len();
        let surface_count = swift_utils::character_count(input_data.convert_target());
        let index_map = LatticeDualIndexMap::new(input_data);
        let lattice_indices = index_map.indices(input_count, surface_count);
        let mut arrivals = Arrivals::new(input_count, surface_count);
        for (&index, (is_head, node_array)) in lattice_indices
            .iter()
            .zip(lattice.indexed_nodes(&lattice_indices))
        {
            self.choose_prevs(&mut arrivals, index, &node_array, n_best);
            for node in &node_array {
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
                    let values: Vec<PValue> = if is_head {
                        guard
                            .prevs
                            .iter()
                            .map(|prev| {
                                prev.total_value()
                                    + w_value
                                    + self.dicdata_store.loaded_cc_value(prev.data().rcid, lcid)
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
                    self.add_results(node, &result);
                } else {
                    let cc_latter = self.dicdata_store.loaded_cc_latter(node.lock().data.rcid);
                    arrivals.push(next_index, node, cc_latter);
                }
            }
        }
        result
    }

    pub fn update_result_node(&mut self, node: &LatticeNodeRef, result_node: &LatticeNodeRef) {
        let rcid = node.lock().data.rcid;
        self.dicdata_store.load_connection(rcid);
        self.add_results(node, result_node);
    }

    fn add_results(&self, node: &LatticeNodeRef, result_node: &LatticeNodeRef) {
        let mut node = node.lock();
        for index in 0..node.prevs.len() {
            let value = *super::super::trap::at_ref(&node.values, index)
                + self
                    .dicdata_store
                    .loaded_input_end_value(&node.data, node.range);
            let newnode = node.get_registered_node(index, value, None);
            result_node.lock().prevs.push(newnode);
        }
    }

    pub fn update_next_nodes(
        &mut self,
        node: &LatticeNodeRef,
        next_nodes: &LatticeNodeArray,
        n_best: usize,
    ) {
        if next_nodes.iter().next().is_none() {
            return;
        }
        let mut node = node.lock();
        let cc_latter = self.dicdata_store.get_cc_latter(node.data.rcid);
        let values: Vec<PValue> = node.values.clone();
        let role = node.role();
        let registered: Vec<RegisteredNode> = (0..node.prevs.len())
            .map(|index| node.get_registered_node(index, 0.0, None))
            .collect();
        let highest_value = values
            .iter()
            .copied()
            .fold(PValue::NEG_INFINITY, PValue::max);
        for nextnode in next_nodes {
            let mut next = nextnode.lock();
            if self.dicdata_store.should_be_removed_node(&next) {
                continue;
            }
            let next_role = next.role();
            let highest_affinity = self.dicdata_store.highest_affinity_value(next_role);
            let highest_neighbor = self.dicdata_store.highest_neighbor_value(role, next_role);
            let connection = cc_latter.get(super::super::trap::to_index(next.data.lcid));
            if is_outranked(
                &next,
                n_best,
                connection + highest_neighbor + highest_value + highest_affinity,
            ) {
                continue;
            }
            let cc_value: PValue =
                connection + self.dicdata_store.get_neighbor_value(role, next_role);
            for (index, &value) in values.iter().enumerate() {
                if is_outranked(&next, n_best, cc_value + value + highest_affinity) {
                    continue;
                }
                let template = super::super::trap::at_ref(&registered, index);
                let left = &template.left_words();
                let mut new_value: PValue =
                    cc_value + value + self.dicdata_store.get_affinity_value(left, next_role);
                if next
                    .prevs
                    .get(n_best.wrapping_sub(1))
                    .is_none_or(|prev| prev.total_value() < new_value)
                {
                    new_value += self.dicdata_store.get_far_value(left, next.homophone());
                }
                let lastindex: usize = next
                    .prevs
                    .iter()
                    .rposition(|prev| prev.total_value() >= new_value)
                    .map_or(0, |position| position + 1);
                if lastindex == n_best {
                    continue;
                }
                let newnode = template.with_total_value(new_value);
                if next.prevs.len() >= n_best {
                    next.prevs.pop();
                }
                next.prevs.insert(lastindex, newnode);
            }
        }
    }
}

fn is_outranked(node: &LatticeNode, n_best: usize, highest: PValue) -> bool {
    node.prevs
        .get(n_best.wrapping_sub(1))
        .is_some_and(|last| last.total_value() >= highest)
}
