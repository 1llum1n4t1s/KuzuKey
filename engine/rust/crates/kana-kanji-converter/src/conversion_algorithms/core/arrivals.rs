use super::super::kana2kanji::Kana2Kanji;
use super::super::lattice::{DualIndex, LatticeNodeArray};
use super::super::lattice_node::LatticeNodeRef;
use super::super::registered_node::RegisteredNode;
use super::super::trap::to_index;
use crate::PValue;
use crate::dictionary_management::affinity::{LeftWords, Role};
use crate::dictionary_management::dicdata_store::CCLatter;

struct Arrival<'a> {
    node: &'a LatticeNodeRef,
    cc_latter: CCLatter,
    role: Role,
    highest_value: PValue,
    is_descending: bool,
    paths: Vec<(PValue, LeftWords)>,
    registered: Vec<Option<RegisteredNode>>,
}

impl Arrival<'_> {
    fn registered(&mut self, path: usize, total_value: PValue) -> Option<RegisteredNode> {
        if self.registered.is_empty() {
            self.registered.resize(self.paths.len(), None);
        }
        let slot = self.registered.get_mut(path)?;
        let node = self.node;
        let template = slot.get_or_insert_with(|| node.lock().get_registered_node(path, 0.0, None));
        Some(template.with_total_value(total_value))
    }
}

pub(super) struct Arrivals<'a> {
    all: Vec<Arrival<'a>>,
    at_input: Vec<Vec<usize>>,
    at_surface: Vec<Vec<usize>>,
}

impl<'a> Arrivals<'a> {
    pub(super) fn new(input_count: usize, surface_count: usize) -> Self {
        Self {
            all: Vec::new(),
            at_input: vec![Vec::new(); input_count],
            at_surface: vec![Vec::new(); surface_count],
        }
    }

    pub(super) fn push(&mut self, at: DualIndex, node: &'a LatticeNodeRef, cc_latter: CCLatter) {
        let guard = node.lock();
        let role = guard.role();
        let paths: Vec<(PValue, LeftWords)> = guard
            .values
            .iter()
            .zip(&guard.prevs)
            .map(|(&value, prev)| (value, prev.left_words().followed_by(role)))
            .collect();
        let arrival = Arrival {
            node,
            cc_latter,
            role,
            highest_value: paths
                .iter()
                .map(|(value, _)| *value)
                .fold(PValue::NEG_INFINITY, PValue::max),
            is_descending: paths.is_sorted_by(|a, b| a.0 >= b.0),
            registered: Vec::new(),
            paths,
        };
        for waiting in [
            at.input_index().and_then(|i| self.at_input.get_mut(i)),
            at.surface_index().and_then(|s| self.at_surface.get_mut(s)),
        ]
        .into_iter()
        .flatten()
        {
            waiting.push(self.all.len());
        }
        self.all.push(arrival);
    }
}

#[derive(Clone, Copy)]
struct Chosen {
    value: PValue,
    arrival: usize,
    path: usize,
}

impl Chosen {
    fn precedes(&self, other: &Self) -> bool {
        self.value > other.value
            || (self.value == other.value
                && (self.arrival, self.path) < (other.arrival, other.path))
    }
}

fn node_role(node: &LatticeNodeRef) -> Role {
    node.lock().role()
}

fn last_kept(chosen: &[Chosen], n_best: usize) -> PValue {
    chosen
        .get(n_best.wrapping_sub(1))
        .map_or(PValue::NEG_INFINITY, |last| last.value)
}

impl Kana2Kanji {
    pub(super) fn choose_prevs(
        &self,
        arrivals: &mut Arrivals<'_>,
        index: DualIndex,
        nodes: &LatticeNodeArray<'_>,
        n_best: usize,
    ) {
        let take =
            |waiting: Option<&mut Vec<usize>>| waiting.map(std::mem::take).unwrap_or_default();
        let at_input = take(
            index
                .input_index()
                .and_then(|i| arrivals.at_input.get_mut(i)),
        );
        let at_surface = take(
            index
                .surface_index()
                .and_then(|s| arrivals.at_surface.get_mut(s)),
        );
        self.choose_prevs_among(
            &mut arrivals.all,
            &at_input,
            nodes.input_indexed_nodes,
            n_best,
        );
        self.choose_prevs_among(
            &mut arrivals.all,
            &at_surface,
            nodes.surface_indexed_nodes,
            n_best,
        );
    }

    fn choose_prevs_among(
        &self,
        arrivals: &mut [Arrival<'_>],
        waiting: &[usize],
        nodes: &[LatticeNodeRef],
        n_best: usize,
    ) {
        if waiting.is_empty() {
            return;
        }
        let mut by_lcid: Vec<((usize, bool), &LatticeNodeRef)> = nodes
            .iter()
            .map(|node| {
                let guard = node.lock();
                (
                    (to_index(guard.data.lcid), guard.role() == Role::Break),
                    node,
                )
            })
            .collect();
        by_lcid.sort_by_key(|(kind, _)| *kind);
        let mut promising: Vec<(PValue, PValue, usize)> = Vec::with_capacity(waiting.len());
        let mut chosen: Vec<Chosen> = Vec::new();
        for group in by_lcid.chunk_by(|a, b| a.0 == b.0) {
            let Some(&((lcid, _), first)) = group.first() else {
                continue;
            };
            promising.clear();
            let next_role = node_role(first);
            let highest_affinity = self.dicdata_store.highest_affinity_value(next_role);
            promising.extend(waiting.iter().filter_map(|&at| {
                let arrival = arrivals.get(at)?;
                let connection = arrival.cc_latter.get(lcid);
                let highest = connection
                    + self
                        .dicdata_store
                        .highest_neighbor_value(arrival.role, next_role)
                    + arrival.highest_value
                    + highest_affinity;
                Some((highest, connection, at))
            }));
            promising.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
            for (_, node) in group {
                let mut next = node.lock();
                if self.dicdata_store.should_be_removed_node(&next) {
                    continue;
                }
                chosen.clear();
                for &(highest, connection, at) in &promising {
                    if highest < last_kept(&chosen, n_best) {
                        break;
                    }
                    if let Some(arrival) = arrivals.get(at) {
                        self.choose_paths(
                            arrival,
                            at,
                            connection,
                            (next.role(), next.homophone()),
                            n_best,
                            &mut chosen,
                        );
                    }
                }
                next.prevs = chosen
                    .iter()
                    .filter_map(|c| arrivals.get_mut(c.arrival)?.registered(c.path, c.value))
                    .collect();
            }
        }
    }

    fn choose_paths(
        &self,
        arrival: &Arrival<'_>,
        at: usize,
        connection: PValue,
        (role, homophone): (Role, u32),
        n_best: usize,
        chosen: &mut Vec<Chosen>,
    ) {
        let cc_value = connection + self.dicdata_store.get_neighbor_value(arrival.role, role);
        let shared_bonus = match arrival.role {
            Role::Function(_) => None,
            Role::Content(_) | Role::Break => arrival
                .paths
                .first()
                .map(|(_, left)| self.dicdata_store.get_affinity_value(left, role)),
        };
        let highest_bonus =
            shared_bonus.unwrap_or_else(|| self.dicdata_store.highest_affinity_value(role));
        for (path, (value, left)) in arrival.paths.iter().enumerate() {
            if cc_value + value + highest_bonus < last_kept(chosen, n_best) {
                if arrival.is_descending {
                    break;
                }
                continue;
            }
            let bonus =
                shared_bonus.unwrap_or_else(|| self.dicdata_store.get_affinity_value(left, role));
            let mut value = cc_value + value + bonus;
            if value >= last_kept(chosen, n_best) {
                value += self.dicdata_store.get_far_value(left, homophone);
            }
            let new = Chosen {
                value,
                arrival: at,
                path,
            };
            let position = chosen.partition_point(|kept| kept.precedes(&new));
            if position < n_best {
                chosen.truncate(n_best - 1);
                chosen.insert(position, new);
            }
        }
    }
}
