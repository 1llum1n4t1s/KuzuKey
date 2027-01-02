use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use swift_utils::character_count;

use super::lattice::LatticeRange;
use super::registered_node::{RegisteredNode, RegisteredNodePayload};
use super::trap::at_ref;
use crate::PValue;
use crate::converter_api::CandidateData;
use crate::dictionary_management::affinity::{Role, homophone, role};
use crate::dictionary_management::entry::DicdataElement;

#[derive(Clone, Debug)]
pub struct LatticeNode {
    pub data: DicdataElement,
    pub prevs: Vec<RegisteredNode>,
    pub values: Vec<PValue>,
    pub range: LatticeRange,
    pub(crate) one_off_katakana: bool,
    pub(crate) from_learned: bool,
    registered_node_payload: Option<Arc<RegisteredNodePayload>>,
    word_count: usize,
    role: Role,
    homophone: u32,
}

impl LatticeNode {
    #[must_use]
    pub fn new(data: DicdataElement, range: LatticeRange) -> Self {
        let values = vec![data.value()];
        let word_count = character_count(&data.word);
        Self {
            word_count,
            role: role(&data.word, data.lcid),
            homophone: homophone(&data),
            data,
            prevs: Vec::new(),
            values,
            range,
            one_off_katakana: false,
            from_learned: false,
            registered_node_payload: None,
        }
    }

    #[must_use]
    pub fn word_count(&self) -> usize {
        self.word_count
    }

    #[must_use]
    pub fn role(&self) -> Role {
        self.role
    }

    #[must_use]
    pub fn homophone(&self) -> u32 {
        self.homophone
    }

    #[must_use]
    pub fn eos_node() -> LatticeNodeRef {
        LatticeNodeRef::new(Self::new(DicdataElement::eos_data(), LatticeRange::zero()))
    }

    pub fn get_registered_node(
        &mut self,
        index: usize,
        value: PValue,
        constraint_state: Option<(usize, usize)>,
    ) -> RegisteredNode {
        let payload = match &self.registered_node_payload {
            Some(payload) if payload.range == self.range => Arc::clone(payload),
            _ => {
                let payload = Arc::new(RegisteredNodePayload::new(self.data.clone(), self.range));
                self.registered_node_payload = Some(Arc::clone(&payload));
                payload
            }
        };
        RegisteredNode::with_payload(
            payload,
            Some(at_ref(&self.prevs, index).clone()),
            value,
            constraint_state,
        )
    }

    #[must_use]
    pub fn get_candidate_data(&self) -> Vec<CandidateData> {
        self.prevs
            .iter()
            .map(RegisteredNode::get_candidate_data)
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct LatticeNodeRef(Arc<Mutex<LatticeNode>>);

impl LatticeNodeRef {
    #[must_use]
    pub fn new(node: LatticeNode) -> Self {
        Self(Arc::new(Mutex::new(node)))
    }

    #[expect(
        clippy::panic,
        reason = "INFALLIBLE: 元のクラスは再入しない。再入は実装の誤りなので止める"
    )]
    pub fn lock(&self) -> MutexGuard<'_, LatticeNode> {
        match self.0.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => panic!("LatticeNode is already borrowed"),
        }
    }

    #[must_use]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
