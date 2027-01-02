use std::sync::Arc;

use super::convert_request_options::ConvertRequestOptions;
use super::kana_kanji_converter::{ConversionSessionID, KanaKanjiConverter};
use crate::conversion_algorithms::lattice::Lattice;
use crate::conversion_algorithms::lattice_node::LatticeNodeRef;
use crate::dictionary_management::left_context::LeftContext;
use crate::input_management::ComposingText;

pub(crate) struct Searched {
    input: ComposingText,
    n_best: usize,
    need_typo_correction: bool,
    left: Option<Arc<LeftContext>>,
    result: LatticeNodeRef,
    lattice: Lattice,
}

struct LookedUp {
    input: ComposingText,
    n_best: usize,
    need_typo_correction: bool,
    lattice: Lattice,
}

pub type DictionaryRequest<'a> = (
    &'a ConversionSessionID,
    &'a ComposingText,
    &'a ConvertRequestOptions,
);

fn same_left(a: Option<&Arc<LeftContext>>, b: Option<&Arc<LeftContext>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

impl KanaKanjiConverter {
    pub fn search_together(&mut self, first: DictionaryRequest, second: DictionaryRequest) {
        let _reads = crate::file_system::ConversionReads::begin();
        let read_failures = crate::file_system::read_failures();
        let looked_up = self.look_up_both(first, second);
        let left = self.converter.dicdata_store.left();
        self.converter.dicdata_store.clear_left();
        if read_failures != crate::file_system::read_failures() {
            return;
        }
        let Some((a, b)) = looked_up else {
            return;
        };
        let converter = &self.converter;
        let search = |request: &LookedUp| {
            converter.search_lattice(&request.input, request.n_best, &request.lattice)
        };
        let results = std::thread::scope(|scope| {
            let beside = std::thread::Builder::new()
                .spawn_scoped(scope, || search(&b))
                .ok()?;
            let first = search(&a);
            Some((first, beside.join().ok()?))
        });
        let Some((first_result, second_result)) = results else {
            return;
        };
        for (session, request, result) in [(first.0, a, first_result), (second.0, b, second_result)]
        {
            if let Some(state) = self.sessions.get_mut(session) {
                state.searched = Some(Arc::new(Searched {
                    input: request.input,
                    n_best: request.n_best,
                    need_typo_correction: request.need_typo_correction,
                    left: left.clone(),
                    result,
                    lattice: request.lattice,
                }));
            }
        }
    }

    fn look_up_both(
        &mut self,
        first: DictionaryRequest,
        second: DictionaryRequest,
    ) -> Option<(LookedUp, LookedUp)> {
        let first = self.look_up_for(first)?;
        let left = self.converter.dicdata_store.left();
        let second = self.look_up_for(second)?;
        same_left(left.as_ref(), self.converter.dicdata_store.left().as_ref())
            .then_some((first, second))
    }

    fn look_up_for(&mut self, (session, input, options): DictionaryRequest) -> Option<LookedUp> {
        let is_new = self
            .sessions
            .get(session)
            .is_some_and(|state| state.previous_input_data.is_none());
        if !is_new
            || options.zenzai_mode.enabled
            || options.should_reset_memory
            || input.convert_target().is_empty()
        {
            return None;
        }
        self.update_if_required(options);
        self.reread_startup_files();
        self.converter
            .dicdata_store
            .set_left(&options.left_words, &mut self.dicdata_store_state);
        let need_typo_correction = Self::is_classic_typo_correction_enabled(options);
        let lattice = self.converter.look_up_lattice(
            input,
            need_typo_correction,
            &mut self.dicdata_store_state,
        );
        self.converter.load_connections(&lattice);
        Some(LookedUp {
            input: input.clone(),
            n_best: options.n_best,
            need_typo_correction,
            lattice,
        })
    }

    pub(super) fn take_searched(
        &mut self,
        input: &ComposingText,
        n_best: usize,
        need_typo_correction: bool,
    ) -> Option<(LatticeNodeRef, Lattice)> {
        let mut searched = None;
        self.update_current_session_state(|state| searched = state.searched.take());
        let searched = Arc::into_inner(searched?)?;
        let left = self.converter.dicdata_store.left();
        (searched.input == *input
            && searched.n_best == n_best
            && searched.need_typo_correction == need_typo_correction
            && same_left(searched.left.as_ref(), left.as_ref()))
        .then_some((searched.result, searched.lattice))
    }
}
