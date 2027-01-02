use super::lattice::Lattice;
use super::lattice_node::LatticeNodeRef;
use super::trap::unwrap_or_trap;
use super::zenzai::PrefixConstraint;
use crate::PValue;
use crate::converter_api::{Candidate, CandidateData};
use crate::dictionary_management::dicdata_store::DicdataStore;
use crate::input_management::ComposingCount;

pub struct Kana2Kanji {
    pub dicdata_store: DicdataStore,
}

impl Kana2Kanji {
    #[must_use]
    pub fn new(dicdata_store: DicdataStore) -> Self {
        Self { dicdata_store }
    }

    #[must_use]
    pub fn process_clause_candidate(&self, data: &CandidateData) -> Candidate {
        let mut mm_value: PValue = 0.0;
        let mut mm_mid: i64 = self.dicdata_store.left_mid();
        for (clause, _) in &data.clauses {
            mm_value += self.dicdata_store.get_mm_value(mm_mid, clause.mid);
            mm_mid = clause.mid;
        }
        let text: String = data
            .clauses
            .iter()
            .map(|(clause, _)| clause.text.as_str())
            .collect();
        let (last_clause, last_value) = unwrap_or_trap(data.clauses.last());
        let value = *last_value + mm_value;
        let last_mid = last_clause.mid;

        let mut composing_count = ComposingCount::InputCount(0);
        for (clause, _) in &data.clauses {
            for range in &clause.ranges {
                composing_count = ComposingCount::composite(composing_count, range.count());
            }
        }
        Candidate::simple(text, value, composing_count, last_mid, data.data.clone())
    }

    pub(crate) fn add_respelled(&mut self, result: &LatticeNodeRef, lattice: &Lattice) {
        let mut best: Option<(usize, PValue)> = None;
        let candidates = result.lock().get_candidate_data();
        for (index, data) in candidates.iter().enumerate() {
            let value = self.process_clause_candidate(data).value;
            if best.is_none_or(|(_, best)| best < value) {
                best = Some((index, value));
            }
        }
        let Some(node) = best.and_then(|(index, _)| result.lock().prevs.get(index).cloned()) else {
            return;
        };
        if let Some(node) =
            self.dicdata_store
                .respell(&node, lattice, &PrefixConstraint::from_bytes(Vec::new()))
        {
            result.lock().prevs.insert(0, node);
        }
    }
}
