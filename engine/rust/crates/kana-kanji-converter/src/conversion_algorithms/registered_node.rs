use std::sync::Arc;

use super::lattice::LatticeRange;
use super::trap::at_ref;
use crate::PValue;
use crate::converter_api::{Candidate, CandidateData, ClauseDataUnit};
use crate::dictionary_management::affinity::{LeftWords, carry};
use crate::dictionary_management::dicdata_store::DicdataStore;
use crate::dictionary_management::entry::{CIDData, DicdataElement, DicdataElementMetadata};

fn clamp_u16(value: usize) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

#[derive(Debug)]
pub struct RegisteredNodePayload {
    pub data: DicdataElement,
    pub range: LatticeRange,
}

impl RegisteredNodePayload {
    #[must_use]
    pub fn new(data: DicdataElement, range: LatticeRange) -> Self {
        Self { data, range }
    }
}

#[derive(Clone, Debug)]
pub struct RegisteredNode {
    payload: Arc<RegisteredNodePayload>,
    prev: Option<Arc<RegisteredNode>>,
    total_value: PValue,
    candidate_utf8_count: u16,
    constraint_matched_utf8_count: u16,
    left_words: LeftWords,
}

impl RegisteredNode {
    #[must_use]
    pub fn new(
        data: DicdataElement,
        registered: Option<RegisteredNode>,
        total_value: PValue,
        range: LatticeRange,
    ) -> Self {
        let candidate_utf8_count = registered
            .as_ref()
            .map_or(0, |node| usize::from(node.candidate_utf8_count))
            + data.word.len();
        let left_words = carry(
            registered
                .as_ref()
                .map_or(LeftWords::EMPTY, |node| node.left_words),
            &data,
        );
        Self {
            left_words,
            payload: Arc::new(RegisteredNodePayload::new(data, range)),
            prev: registered.map(Arc::new),
            total_value,
            candidate_utf8_count: clamp_u16(candidate_utf8_count),
            constraint_matched_utf8_count: 0,
        }
    }

    #[must_use]
    pub fn with_payload(
        payload: Arc<RegisteredNodePayload>,
        registered: Option<RegisteredNode>,
        total_value: PValue,
        constraint_state: Option<(usize, usize)>,
    ) -> Self {
        let candidate_utf8_count = constraint_state.map_or_else(
            || {
                registered
                    .as_ref()
                    .map_or(0, |node| usize::from(node.candidate_utf8_count))
                    + payload.data.word.len()
            },
            |(_, total)| total,
        );
        let left_words = carry(
            registered
                .as_ref()
                .map_or(LeftWords::EMPTY, |node| node.left_words),
            &payload.data,
        );
        Self {
            left_words,
            payload,
            prev: registered.map(Arc::new),
            total_value,
            candidate_utf8_count: clamp_u16(candidate_utf8_count),
            constraint_matched_utf8_count: clamp_u16(
                constraint_state.map_or(0, |(matched, _)| matched),
            ),
        }
    }

    #[must_use]
    pub fn with_total_value(&self, total_value: PValue) -> Self {
        Self {
            total_value,
            ..self.clone()
        }
    }

    #[must_use]
    pub fn data(&self) -> &DicdataElement {
        &self.payload.data
    }

    #[must_use]
    pub fn left_words(&self) -> LeftWords {
        self.left_words
    }

    #[must_use]
    pub fn prev(&self) -> Option<&RegisteredNode> {
        self.prev.as_deref()
    }

    #[must_use]
    pub fn total_value(&self) -> PValue {
        self.total_value
    }

    #[must_use]
    pub fn candidate_utf8_count(&self) -> u16 {
        self.candidate_utf8_count
    }

    #[must_use]
    pub fn constraint_matched_utf8_count(&self) -> u16 {
        self.constraint_matched_utf8_count
    }

    #[must_use]
    pub fn range(&self) -> LatticeRange {
        self.payload.range
    }

    #[must_use]
    pub fn bos_node() -> Self {
        Self::new(DicdataElement::bos_data(), None, 0.0, LatticeRange::zero())
    }

    #[must_use]
    pub fn after_left(value: PValue, left_words: LeftWords) -> Self {
        Self {
            total_value: value,
            left_words,
            ..Self::bos_node()
        }
    }

    #[must_use]
    pub fn from_last_candidate(candidate: &Candidate) -> Self {
        Self::new(
            DicdataElement::new(
                "",
                "",
                CIDData::Bos.cid(),
                candidate
                    .data
                    .last()
                    .map_or(CIDData::Bos.cid(), |element| element.rcid),
                candidate.last_mid,
                0.0,
                0.0,
                DicdataElementMetadata::EMPTY,
            ),
            None,
            0.0,
            LatticeRange::zero(),
        )
    }

    #[must_use]
    pub fn get_candidate_data(&self) -> CandidateData {
        let mut chain: Vec<&RegisteredNode> = Vec::with_capacity(8);
        let mut non_empty_count: usize = 0;
        let mut cursor: Option<&RegisteredNode> = Some(self);
        while let Some(node) = cursor {
            chain.push(node);
            if !node.data().word.is_empty() {
                non_empty_count += 1;
            }
            cursor = node.prev();
        }
        chain.reverse();

        let head = *at_ref(&chain, 0);
        let mut clauses: Vec<(ClauseDataUnit, PValue)> = Vec::with_capacity(non_empty_count + 1);
        let mut data: Vec<DicdataElement> = Vec::with_capacity(non_empty_count);
        let mut unit = ClauseDataUnit::new();
        unit.mid = head.data().mid;
        unit.ranges = vec![head.range()];
        let mut last_clause = unit;
        let mut last_value: PValue = 0.0;

        for i in 1..chain.len() {
            let node = *at_ref(&chain, i);
            if node.data().word.is_empty() {
                continue;
            }

            let prev_node = *at_ref(&chain, i - 1);
            if last_clause.text.is_empty()
                || !DicdataStore::is_clause(prev_node.data().rcid, node.data().lcid)
            {
                last_clause.text.push_str(&node.data().word);
                last_clause.ranges.push(node.range());
                if (last_clause.mid == 500 && node.data().mid != 500)
                    || DicdataStore::include_mm_value_calculation(node.data())
                {
                    last_clause.mid = node.data().mid;
                }
                data.push(node.data().clone());
                last_clause.data_end_index = data.len() as isize - 1;
                last_value = node.total_value();
            } else {
                let mut new_unit = ClauseDataUnit::new();
                new_unit.text.clone_from(&node.data().word);
                new_unit.ranges.push(node.range());
                if DicdataStore::include_mm_value_calculation(node.data()) {
                    new_unit.mid = node.data().mid;
                }
                last_clause.next_lcid = node.data().lcid;
                data.push(node.data().clone());
                new_unit.data_end_index = data.len() as isize - 1;
                clauses.push((std::mem::replace(&mut last_clause, new_unit), last_value));
                last_value = node.total_value();
            }
        }
        clauses.push((last_clause, last_value));
        CandidateData {
            left_words: head.left_words(),
            ..CandidateData::new(clauses, data)
        }
    }
}
