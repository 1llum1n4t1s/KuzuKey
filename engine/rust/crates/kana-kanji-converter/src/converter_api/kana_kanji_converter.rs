use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use swift_utils::{StringUtils, characters};

use super::convert_request_options::{
    ConvertRequestOptions, PersonalizationMode, ZenzaiVersionDependentMode,
};
use super::keyboard_language::KeyboardLanguage;
use super::random::unique_identifier;
use super::search_together::Searched;
use super::special_conversion::{
    CalendarSpecialCandidateProvider, CommaSeparatedNumberSpecialCandidateProvider,
    EmailAddressSpecialCandidateProvider, SpecialCandidateProvider,
    TimeExpressionSpecialCandidateProvider, UnicodeSpecialCandidateProvider,
    VersionSpecialCandidateProvider,
};
use super::spell_checker::SpellChecker;
use super::util::{has_prefix_string, to_isize};
use super::{Candidate, ConversionResult};
use crate::conversion_algorithms::kana2kanji::Kana2Kanji;
use crate::conversion_algorithms::lattice::Lattice;
use crate::conversion_algorithms::post_composition_prediction_candidate::PostCompositionPredictionCandidate;
use crate::conversion_algorithms::prediction::{
    PredictiveInputCacheContext, PredictiveInputCacheEntry, StablePredictionCandidateCacheEntry,
};
use crate::conversion_algorithms::zenzai::zenz::zenz::Zenz;
use crate::conversion_algorithms::zenzai::zenz::zenz_context::ZenzaiMemoizationCache;
use crate::conversion_algorithms::zenzai::zenz::zenzai_typo_candidate_generator::{
    ExperimentalTypoCorrectionConfig, NGramCache, TypoCorrectionLanguageModel, ZenzaiTypoCandidate,
    ZenzaiTypoCandidateGenerator, ZenzaiTypoGenerationCache, ZenzaiTypoGenerationMetrics,
};
use crate::conversion_algorithms::zenzai::{PrefixConstraint, ZenzaiCache};
use crate::dictionary_management::affinity::role;
use crate::dictionary_management::dicdata_store::DicdataStore;
use crate::dictionary_management::dicdata_store_state::DicdataStoreState;
use crate::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use crate::dictionary_management::learning_memory::{LearningConfig, LearningMemoryError};
use crate::dictionary_management::left_context::LeftContext;
use crate::input_management::{ComposingText, InputStyle};
use efficient_ngram::{EfficientNGram, ZenzTokenizer};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConversionSessionID {
    raw_value: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConversionSessionError {
    UnknownSession(ConversionSessionID),
}

impl std::fmt::Display for ConversionSessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownSession(id) => write!(f, "unknown session: {}", id.raw_value),
        }
    }
}

impl std::error::Error for ConversionSessionError {}

#[derive(Clone, Default)]
pub(crate) struct ConversionSessionState {
    pub(crate) previous_input_data: Option<ComposingText>,
    pub(crate) lattice: Lattice,
    pub(crate) completed_data: Option<Candidate>,
    pub(crate) zenzai_cache: Option<ZenzaiCache>,
    pub(crate) zenzai_typo_cache: ZenzaiTypoGenerationCache,
    pub(crate) ngram_cache: NGramCache,
    pub(crate) predictive_input_cache: Option<PredictiveInputCacheEntry>,
    pub(crate) stable_prediction_candidate_cache: Option<StablePredictionCandidateCacheEntry>,
    pub(crate) last_data: Option<DicdataElement>,
    pub(crate) left: Option<Arc<LeftContext>>,
    pub(crate) searched: Option<Arc<Searched>>,
}

fn default_session_id() -> ConversionSessionID {
    ConversionSessionID {
        raw_value: "default".to_owned(),
    }
}

pub(crate) type ZenzaiPersonalization = (PersonalizationMode, EfficientNGram, EfficientNGram);

pub struct KanaKanjiConverter {
    pub(crate) converter: Kana2Kanji,
    pub(crate) sessions: HashMap<ConversionSessionID, ConversionSessionState>,
    pub(crate) active_session_id: ConversionSessionID,
    pub(crate) checker: SpellChecker,
    checker_initialized: HashMap<KeyboardLanguage, bool>,
    zenz: Option<Arc<Zenz>>,
    pub(crate) zenzai_memoization_cache: Arc<ZenzaiMemoizationCache>,
    zenzai_personalization: Option<ZenzaiPersonalization>,
    zenz_status: String,
    pub(crate) dicdata_store_state: DicdataStoreState,
}

impl KanaKanjiConverter {
    #[must_use]
    pub fn new(dicdata_store: DicdataStore) -> Self {
        let dicdata_store_state = dicdata_store.prepare_state();
        let default_id = default_session_id();
        Self {
            converter: Kana2Kanji::new(dicdata_store),
            sessions: HashMap::from([(default_id.clone(), ConversionSessionState::default())]),
            active_session_id: default_id,
            checker: SpellChecker::new(),
            checker_initialized: HashMap::from([
                (KeyboardLanguage::None, true),
                (KeyboardLanguage::JaJP, true),
            ]),
            zenz: None,
            zenzai_memoization_cache: Arc::new(ZenzaiMemoizationCache::default()),
            zenzai_personalization: None,
            zenz_status: String::new(),
            dicdata_store_state,
        }
    }

    #[must_use]
    pub fn with_dictionary_url(dictionary_url: &Path, preload_dictionary: bool) -> Self {
        Self::new(DicdataStore::new(dictionary_url, preload_dictionary))
    }

    pub fn standard_words(&mut self, ruby: &str) -> Vec<DicdataElement> {
        self.converter
            .dicdata_store
            .standard_words(ruby, &mut self.dicdata_store_state)
    }

    pub fn user_words(&mut self, ruby: &str) -> Vec<DicdataElement> {
        self.converter
            .dicdata_store
            .user_words(ruby, &mut self.dicdata_store_state)
    }

    #[must_use]
    pub fn neighbor_value(&self, left: &DicdataElement, right: &DicdataElement) -> crate::PValue {
        self.converter
            .dicdata_store
            .get_neighbor_value(role(&left.word, left.rcid), role(&right.word, right.lcid))
    }

    #[must_use]
    pub fn without_dictionary() -> Self {
        Self::with_dictionary_url(Path::new("/dev/null"), false)
    }

    #[must_use]
    pub fn default_special_candidate_providers() -> Vec<Arc<dyn SpecialCandidateProvider>> {
        vec![
            Arc::new(CalendarSpecialCandidateProvider),
            Arc::new(EmailAddressSpecialCandidateProvider),
            Arc::new(UnicodeSpecialCandidateProvider),
            Arc::new(VersionSpecialCandidateProvider),
            Arc::new(TimeExpressionSpecialCandidateProvider),
            Arc::new(CommaSeparatedNumberSpecialCandidateProvider),
        ]
    }

    #[must_use]
    pub fn zenz_status(&self) -> &str {
        &self.zenz_status
    }

    #[must_use]
    pub const fn dicdata_store(&self) -> &DicdataStore {
        &self.converter.dicdata_store
    }

    #[must_use]
    pub const fn dicdata_store_state(&self) -> &DicdataStoreState {
        &self.dicdata_store_state
    }

    pub(crate) fn current_session_state(&self) -> Option<&ConversionSessionState> {
        self.sessions.get(&self.active_session_id)
    }

    pub(crate) fn update_current_session_state(
        &mut self,
        update: impl FnOnce(&mut ConversionSessionState),
    ) {
        update(
            self.sessions
                .entry(self.active_session_id.clone())
                .or_default(),
        );
    }

    pub fn create_session(&mut self) -> ConversionSessionID {
        let session_id = ConversionSessionID {
            raw_value: unique_identifier(),
        };
        self.sessions
            .insert(session_id.clone(), ConversionSessionState::default());
        session_id
    }

    pub fn remove_session(&mut self, session_id: &ConversionSessionID) {
        if *session_id == default_session_id() {
            self.sessions
                .insert(session_id.clone(), ConversionSessionState::default());
            return;
        }
        self.sessions.remove(session_id);
        if self.active_session_id == *session_id {
            self.active_session_id = default_session_id();
        }
    }

    pub fn remove_sessions_in_background(&mut self, session_ids: &[ConversionSessionID]) {
        let removed: Vec<ConversionSessionState> = session_ids
            .iter()
            .filter_map(|session_id| {
                let state = self.sessions.remove(session_id);
                self.remove_session(session_id);
                state
            })
            .collect();
        if !removed.is_empty() {
            let _ = std::thread::Builder::new().spawn(move || drop(removed));
        }
    }

    pub fn with_session<R>(
        &mut self,
        session_id: &ConversionSessionID,
        operation: impl FnOnce(&mut Self) -> R,
    ) -> Result<R, ConversionSessionError> {
        if !self.sessions.contains_key(session_id) {
            return Err(ConversionSessionError::UnknownSession(session_id.clone()));
        }
        let previous_session_id = self.active_session_id.clone();
        self.active_session_id = session_id.clone();
        let result = operation(self);
        self.active_session_id = previous_session_id;
        Ok(result)
    }

    pub(crate) fn with_scratch_session<T>(&mut self, body: impl FnOnce(&mut Self) -> T) -> T {
        let scratch_id = ConversionSessionID {
            raw_value: format!("scratch-{}", unique_identifier()),
        };
        let state = self.current_session_state().cloned().unwrap_or_default();
        self.sessions.insert(scratch_id.clone(), state);
        let previous_session_id = self.active_session_id.clone();
        let saved_personalization = self.zenzai_personalization.clone();
        self.active_session_id = scratch_id.clone();
        let result = body(self);
        self.active_session_id = previous_session_id;
        self.zenzai_personalization = saved_personalization;
        self.sessions.remove(&scratch_id);
        result
    }

    pub fn stop_composition(&mut self) {
        if let Some(zenz) = &self.zenz {
            zenz.end_session();
        }
        self.zenzai_personalization = None;
        self.sessions.insert(
            self.active_session_id.clone(),
            ConversionSessionState::default(),
        );
    }

    pub(crate) fn reread_startup_files(&mut self) {
        if self
            .converter
            .dicdata_store
            .reread_startup_files(&mut self.dicdata_store_state, false)
        {
            self.discard_cached_conversions();
        }
    }

    pub fn retry_unread_files(&mut self) -> bool {
        if self
            .converter
            .dicdata_store
            .reread_startup_files(&mut self.dicdata_store_state, true)
        {
            self.discard_cached_conversions();
        }
        !self.converter.dicdata_store.char_table_unread()
    }

    pub(crate) fn discard_cached_conversions(&mut self) {
        for state in self.sessions.values_mut() {
            state.stable_prediction_candidate_cache = None;
            state.zenzai_cache = None;
        }
        self.discard_lattices();
    }

    fn discard_lattices(&mut self) {
        for state in self.sessions.values_mut() {
            state.previous_input_data = None;
            state.lattice = Lattice::default();
            state.completed_data = None;
            if let Some(cache) = &mut state.zenzai_cache {
                cache.forget_lattice();
            }
            state.searched = None;
        }
        self.purge_zenzai_memoization_cache();
    }

    pub fn purge_zenzai_memoization_cache(&mut self) {
        self.zenzai_memoization_cache = Arc::new(ZenzaiMemoizationCache::default());
    }

    #[must_use]
    pub fn zenzai_memoization_cache(&self) -> &Arc<ZenzaiMemoizationCache> {
        &self.zenzai_memoization_cache
    }

    pub(crate) fn get_zenzai_personalization(
        &mut self,
        mode: Option<&PersonalizationMode>,
    ) -> Option<ZenzaiPersonalization> {
        let mode = mode?;
        if let Some(personalization) = &self.zenzai_personalization
            && personalization.0 == *mode
        {
            return Some(personalization.clone());
        }
        #[expect(clippy::expect_used, reason = "Swift の ZenzTokenizer() は失敗しない")]
        let tokenizer = ZenzTokenizer::new(true).expect("tokenizer");
        let n = i64::try_from(mode.n).unwrap_or(i64::MAX);
        let base_model =
            EfficientNGram::new(&mode.base_ngram_language_model, n, mode.d, &tokenizer);
        let personal_model =
            EfficientNGram::new(&mode.personal_ngram_language_model, n, mode.d, &tokenizer);
        let personalization = (mode.clone(), base_model, personal_model);
        self.zenzai_personalization = Some(personalization.clone());
        Some(personalization)
    }

    fn cached_predictive_input_text(
        &mut self,
        context: &PredictiveInputCacheContext,
        composing_text: &ComposingText,
        count: isize,
    ) -> Option<(String, isize)> {
        let predictive_input_cache = self
            .current_session_state()
            .and_then(|state| state.predictive_input_cache.clone())?;
        if predictive_input_cache.context != *context {
            self.invalidate_predictive_input_cache();
            return None;
        }
        let Some(predicted_text) =
            predictive_input_cache.remaining_prediction(composing_text.convert_target(), count)
        else {
            self.invalidate_predictive_input_cache();
            return None;
        };
        Some((predicted_text, 0))
    }

    fn invalidate_predictive_input_cache(&mut self) {
        self.update_current_session_state(|state| state.predictive_input_cache = None);
    }

    pub(crate) fn invalidate_stable_prediction_candidate_cache(&mut self) {
        self.update_current_session_state(|state| state.stable_prediction_candidate_cache = None);
    }

    pub(crate) fn stable_prediction_candidates(
        &mut self,
        composing_text: &ComposingText,
        input_style: &InputStyle,
    ) -> Vec<Candidate> {
        let Some(stable_prediction_candidate_cache) = self
            .current_session_state()
            .and_then(|state| state.stable_prediction_candidate_cache.clone())
        else {
            return Vec::new();
        };
        let source = self
            .converter
            .resolve_predictive_input_source(composing_text, input_style);
        let candidates = stable_prediction_candidate_cache.compatible_candidates(
            composing_text.convert_target(),
            &source.base_convert_target,
            &source.possible_nexts,
        );
        if candidates.is_empty() {
            self.invalidate_stable_prediction_candidate_cache();
        }
        candidates
    }

    pub(crate) fn update_stable_prediction_candidate_cache(
        &mut self,
        input_data: &ComposingText,
        input_style: &InputStyle,
        candidates: &[Candidate],
    ) {
        if candidates.is_empty() {
            self.invalidate_stable_prediction_candidate_cache();
            return;
        }
        let source = self
            .converter
            .resolve_predictive_input_source(input_data, input_style);
        let entry = StablePredictionCandidateCacheEntry {
            original_convert_target: input_data.convert_target().to_owned(),
            suffix_count: to_isize(source.dropped_suffix_count),
            candidates: candidates.to_vec(),
        };
        self.update_current_session_state(|state| {
            state.stable_prediction_candidate_cache = Some(entry);
        });
    }

    pub(crate) fn get_model(&mut self, model_url: &Path) -> Option<Arc<Zenz>> {
        if let Some(model) = &self.zenz
            && model.resource_url == model_url
        {
            self.zenz_status = format!("load {}", model_url.display());
            return Some(Arc::clone(model));
        }
        match Zenz::shared(model_url) {
            Ok(zenz) => {
                self.zenz = Some(Arc::clone(&zenz));
                self.purge_zenzai_memoization_cache();
                for state in self.sessions.values_mut() {
                    state.zenzai_typo_cache.invalidate_for_model_change();
                }
                self.zenz_status = format!("load {}", model_url.display());
                self.zenz.clone()
            }
            Err(error) => {
                self.zenz_status = format!("load {}    {}", model_url.display(), error);
                None
            }
        }
    }

    #[expect(clippy::too_many_arguments, reason = "Swift の引数と同じ")]
    pub fn predict_next_input_text(
        &mut self,
        left_side_context: &str,
        composing_text: &ComposingText,
        count: isize,
        min_length: isize,
        max_entropy: Option<f32>,
        options: &ConvertRequestOptions,
        input_style: &InputStyle,
        debug_possible_nexts: bool,
    ) -> (String, isize) {
        if !options.zenzai_mode.enabled {
            self.invalidate_predictive_input_cache();
            swift_utils::stdout::print_line("zenz mode is disabled");
            return (String::new(), 0);
        }
        if !matches!(
            options.zenzai_mode.version_dependent_mode,
            ZenzaiVersionDependentMode::V3(_)
        ) {
            self.invalidate_predictive_input_cache();
            swift_utils::stdout::print_line("input prediction requires zenz-v3 models");
            return (String::new(), 0);
        }
        let cache_context = PredictiveInputCacheContext {
            left_side_context: left_side_context.to_owned(),
            input_style: input_style.clone(),
            weight_url: options.zenzai_mode.weight_url.clone(),
            version_dependent_config: options.zenzai_mode.version_dependent_mode.clone(),
        };
        if let Some(cached_prediction) =
            self.cached_predictive_input_text(&cache_context, composing_text, count)
        {
            return cached_prediction;
        }
        let Some(zenz) = self.get_model(&options.zenzai_mode.weight_url) else {
            self.invalidate_predictive_input_cache();
            swift_utils::stdout::print_line("zenz-v3 model unavailable");
            return (String::new(), 0);
        };
        let source = self
            .converter
            .resolve_predictive_input_source(composing_text, input_style);
        if debug_possible_nexts {
            swift_utils::stdout::print_line(&format!("possibleNexts: {:?}", source.possible_nexts));
        }
        let predicted_text = zenz.predict_next_input_text(
            left_side_context,
            &source.base_convert_target,
            count,
            min_length,
            max_entropy,
            &options.zenzai_mode.version_dependent_mode,
            &source.possible_nexts,
        );
        if predicted_text.is_empty() {
            self.invalidate_predictive_input_cache();
        } else {
            let entry = PredictiveInputCacheEntry {
                context: cache_context,
                original_convert_target: composing_text.convert_target().to_owned(),
                suffix_count: to_isize(source.dropped_suffix_count),
                predicted_text: predicted_text.clone(),
            };
            self.update_current_session_state(|state| state.predictive_input_cache = Some(entry));
        }
        (predicted_text, to_isize(source.dropped_suffix_count))
    }

    pub fn experimental_request_typo_correction(
        &mut self,
        left_side_context: &str,
        composing_text: &ComposingText,
        options: &ConvertRequestOptions,
        input_style: &InputStyle,
        config: &ExperimentalTypoCorrectionConfig,
    ) -> Vec<ZenzaiTypoCandidate> {
        swift_utils::debug!(
            "[Warning] KanaKanjiConverter.experimentalRequestTypoCorrection is experimental and may change without notice."
        );
        match config.language_model {
            TypoCorrectionLanguageModel::Zenz => {
                if !options.zenzai_mode.enabled {
                    swift_utils::debug!("zenz mode is disabled");
                    return Vec::new();
                }
                let Some(zenz) = self.get_model(&options.zenzai_mode.weight_url) else {
                    swift_utils::debug!("zenz model unavailable");
                    return Vec::new();
                };
                let mut cache = self.take_zenzai_typo_cache();
                let result = zenz.generate_typo_candidates(
                    left_side_context,
                    composing_text,
                    input_style,
                    config,
                    &mut cache,
                );
                self.restore_zenzai_typo_cache(cache);
                result
            }
            TypoCorrectionLanguageModel::Ngram(_) => {
                let mut ngram_cache = self.take_ngram_cache();
                let context =
                    ZenzaiTypoCandidateGenerator::resolve_ngram_context(config, &mut ngram_cache);
                self.update_current_session_state(|state| state.ngram_cache = ngram_cache);
                let Some(mut context) = context else {
                    return Vec::new();
                };
                let mut cache = self.take_zenzai_typo_cache();
                let result = ZenzaiTypoCandidateGenerator::generate(
                    &mut context,
                    left_side_context,
                    composing_text,
                    input_style,
                    config,
                    &mut cache,
                );
                self.restore_zenzai_typo_cache(cache);
                result
            }
        }
    }

    fn take_zenzai_typo_cache(&mut self) -> ZenzaiTypoGenerationCache {
        let id = self.active_session_id.clone();
        std::mem::take(&mut self.sessions.entry(id).or_default().zenzai_typo_cache)
    }

    fn take_ngram_cache(&mut self) -> NGramCache {
        let id = self.active_session_id.clone();
        std::mem::take(&mut self.sessions.entry(id).or_default().ngram_cache)
    }

    fn restore_zenzai_typo_cache(&mut self, cache: ZenzaiTypoGenerationCache) {
        self.update_current_session_state(|state| state.zenzai_typo_cache = cache);
    }

    #[must_use]
    pub fn latest_experimental_typo_correction_metrics(&self) -> ZenzaiTypoGenerationMetrics {
        self.current_session_state()
            .map(|state| state.zenzai_typo_cache.last_metrics.clone())
            .unwrap_or_default()
    }

    pub fn set_keyboard_language(&mut self, language: KeyboardLanguage) {
        self.dicdata_store_state.update_keyboard_language(language);
        if !self
            .checker_initialized
            .get(&language)
            .copied()
            .unwrap_or(false)
        {
            match language {
                KeyboardLanguage::EnUS => {
                    let _ = self.checker.completions((0, 1), "a", "en-US");
                    self.checker_initialized.insert(language, true);
                }
                KeyboardLanguage::ElGR => {
                    let _ = self.checker.completions((0, 1), "a", "el-GR");
                    self.checker_initialized.insert(language, true);
                }
                KeyboardLanguage::None | KeyboardLanguage::JaJP => {
                    self.checker_initialized.insert(language, true);
                }
            }
        }
    }

    pub fn import_dynamic_user_dictionary(
        &mut self,
        dicdata: Vec<DicdataElement>,
        shortcuts: Vec<DicdataElement>,
    ) {
        self.dicdata_store_state
            .import_dynamic_user_dictionary(dicdata, shortcuts);
    }

    #[must_use]
    pub fn split_user_dictionary_entries(
        &self,
        entries: Vec<DicdataElement>,
    ) -> (Vec<DicdataElement>, Vec<DicdataElement>) {
        self.converter
            .dicdata_store
            .split_user_dictionary_entries(entries)
    }

    pub fn export_user_dictionary(
        &self,
        words: &[DicdataElement],
        shortcuts: &[DicdataElement],
        directory: &Path,
    ) -> std::io::Result<()> {
        self.converter
            .dicdata_store
            .export_user_dictionary(words, shortcuts, directory)
    }

    pub fn update_user_dictionary_url(&mut self, new_url: &Path, force_reload: bool) {
        self.dicdata_store_state
            .update_user_dictionary_url(new_url, force_reload);
        if force_reload {
            self.converter.dicdata_store.forget_left();
            self.discard_lattices();
            self.forget_removed_user_words();
        }
    }

    fn forget_removed_user_words(&mut self) {
        let mut sessions = std::mem::take(&mut self.sessions);
        for cache in sessions
            .values_mut()
            .filter_map(|state| state.stable_prediction_candidate_cache.as_mut())
        {
            cache.candidates.retain(|candidate| {
                candidate.data.iter().all(|word| {
                    !word
                        .metadata
                        .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY)
                        || self
                            .user_words(&word.ruby)
                            .iter()
                            .any(|registered| registered.word == word.word)
                })
            });
        }
        self.sessions = sessions;
    }

    pub fn update_learning_config(&mut self, new_config: LearningConfig) {
        self.dicdata_store_state.update_learning_config(new_config);
    }

    pub fn set_completed_data(&mut self, candidate: Candidate) {
        self.update_current_session_state(|state| state.completed_data = Some(candidate));
    }

    pub fn accept_prediction_candidate(
        &mut self,
        candidate: &Candidate,
        composing_text: &mut ComposingText,
    ) -> bool {
        if composing_text.is_empty() || !composing_text.is_at_end_index() {
            return false;
        }
        let candidate_ruby: String = candidate
            .data
            .iter()
            .map(|element| element.ruby.as_str())
            .collect::<String>()
            .to_hiragana();
        if candidate_ruby.is_empty() {
            return false;
        }
        let input_style = composing_text
            .input()
            .last()
            .map_or(InputStyle::Direct, |element| element.input_style.clone());
        let source = self
            .converter
            .resolve_predictive_input_source(composing_text, &input_style);
        let current_ruby = source.base_convert_target.to_hiragana();
        if !has_prefix_string(&candidate_ruby, &current_ruby)
            || characters(&candidate_ruby).len() <= characters(&current_ruby).len()
        {
            return false;
        }
        let remaining_ruby =
            super::util::drop_first(&candidate_ruby, characters(&current_ruby).len());

        if source.dropped_suffix_count > 0 {
            composing_text
                .delete_backward_from_cursor_position(to_isize(source.dropped_suffix_count));
        }
        composing_text.insert_str_at_cursor_position(&remaining_ruby, &InputStyle::Direct);

        self.invalidate_stable_prediction_candidate_cache();
        self.update_current_session_state(|state| {
            state.zenzai_cache = Some(state.zenzai_cache.as_ref().map_or_else(
                || {
                    ZenzaiCache::new(
                        state.previous_input_data.clone().unwrap_or_default(),
                        PrefixConstraint::new(Vec::new(), false, false, None),
                        Some(candidate.clone()),
                        Some(candidate.clone()),
                        Some(candidate.clone()),
                    )
                },
                |cache| cache.setting_prefix_candidate(candidate),
            ));
        });
        true
    }

    pub fn update_learning_data(&mut self, candidate: &Candidate) {
        let last_data = self
            .current_session_state()
            .and_then(|state| state.last_data.clone());
        self.dicdata_store_state
            .update_learning_data(candidate, last_data.as_ref());
        let new_last = candidate.data.last().cloned();
        self.update_current_session_state(|state| state.last_data = new_last);
    }

    pub fn update_learning_data_with_prediction(
        &mut self,
        candidate: &Candidate,
        prediction_candidate: &PostCompositionPredictionCandidate,
    ) {
        self.dicdata_store_state
            .update_learning_data_with_prediction(candidate, prediction_candidate);
        let new_last = prediction_candidate.last_data().cloned();
        self.update_current_session_state(|state| state.last_data = new_last);
    }

    pub fn commit_update_learning_data(&mut self) -> Result<(), LearningMemoryError> {
        self.dicdata_store_state.save_memory()
    }

    pub fn remove_stale_learning_files(&mut self) -> std::io::Result<()> {
        self.dicdata_store_state.remove_stale_learning_files()
    }

    pub fn forget_memory(&mut self, candidate: &Candidate) -> Result<(), LearningMemoryError> {
        self.dicdata_store_state.forget_memory(candidate)
    }

    pub fn forget_memory_of_reading(
        &mut self,
        candidate: &Candidate,
    ) -> Result<(), LearningMemoryError> {
        self.dicdata_store_state.forget_memory_of_reading(candidate)
    }

    pub fn reset_memory(&mut self) -> std::io::Result<()> {
        self.dicdata_store_state.reset_memory()
    }

    pub fn merge_candidates(&mut self, left: &Candidate, right: &Candidate) -> Candidate {
        self.converter.merge_candidates(left, right)
    }

    #[must_use]
    pub fn get_appropriate_actions(&self, candidate: &Candidate) -> Vec<super::CompleteAction> {
        const MOVE_ONE: [&str; 15] = [
            "[]", "()", "｛｝", "〈〉", "〔〕", "（）", "「」", "『』", "【】", "{}", "<>", "《》",
            "\"\"", "''", "””",
        ];
        if MOVE_ONE
            .iter()
            .any(|text| super::util::same_string(text, &candidate.text))
        {
            return vec![super::CompleteAction::MoveCursor(-1)];
        }
        if super::util::same_string("{{}}", &candidate.text) {
            return vec![super::CompleteAction::MoveCursor(-2)];
        }
        Vec::new()
    }

    pub(crate) fn empty_result() -> ConversionResult {
        ConversionResult::new(Vec::new(), Vec::new(), Vec::new(), Vec::new())
    }

    #[must_use]
    pub fn memory_url(&self) -> Option<PathBuf> {
        self.dicdata_store_state.memory_url()
    }
}
