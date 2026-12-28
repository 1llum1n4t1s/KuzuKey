//! `ConverterAPI/KanaKanjiConverter.swift`（セッション・学習・モデル周り。候補の組み立ては `converter_candidates.rs`・`converter_process_result.rs`）
//!
//! 元は参照型（`final class`）。Rust では所有する値にして、状態を変える関数は `&mut self` で受ける。
//! Zenzai 側は `conversion_algorithms::zenzai` の本物を使う。元の Windows ビルド（feature `zenzai` なし）では
//! `Zenz::shared` が必ず失敗するので、`getModel` は nil を返す。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use swift_utils::{StringUtils, characters};

use super::convert_request_options::{
    ConvertRequestOptions, PersonalizationMode, ZenzaiVersionDependentMode,
};
use super::keyboard_language::KeyboardLanguage;
use super::random::unique_identifier;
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
use crate::dictionary_management::entry::DicdataElement;
use crate::dictionary_management::learning_memory::{LearningConfig, LearningMemoryError};
use crate::dictionary_management::left_context::LeftContext;
use crate::input_management::{ComposingText, InputStyle};
use efficient_ngram::{EfficientNGram, ZenzTokenizer};

/// `KanaKanjiConverter.ConversionSessionID`: 1つのConverterを複数の入力セッションで共有するための識別子。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConversionSessionID {
    raw_value: String,
}

/// `KanaKanjiConverter.ConversionSessionError`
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

/// `KanaKanjiConverter.ConversionSessionState`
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
    /// `lattice` を作ったときの、左の文の終わり（ADR-038）
    pub(crate) left: Option<Arc<LeftContext>>,
}

fn default_session_id() -> ConversionSessionID {
    ConversionSessionID {
        raw_value: "default".to_owned(),
    }
}

/// `(mode: PersonalizationMode, base: EfficientNGram, personal: EfficientNGram)`
pub(crate) type ZenzaiPersonalization = (PersonalizationMode, EfficientNGram, EfficientNGram);

/// `final class KanaKanjiConverter`: かな漢字変換の管理を受け持つクラス
pub struct KanaKanjiConverter {
    pub(crate) converter: Kana2Kanji,
    pub(crate) sessions: HashMap<ConversionSessionID, ConversionSessionState>,
    pub(crate) active_session_id: ConversionSessionID,
    pub(crate) checker: SpellChecker,
    checker_initialized: HashMap<KeyboardLanguage, bool>,
    /// Zenzaiのためのzenzモデル
    zenz: Option<Arc<Zenz>>,
    /// 完全な入力・文脈・制約をキーにする純粋なメモ化結果
    pub(crate) zenzai_memoization_cache: Arc<ZenzaiMemoizationCache>,
    zenzai_personalization: Option<ZenzaiPersonalization>,
    zenz_status: String,
    pub(crate) dicdata_store_state: DicdataStoreState,
}

impl KanaKanjiConverter {
    /// `init(dicdataStore:)`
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

    /// `init(dictionaryURL:preloadDictionary:)`
    #[must_use]
    pub fn with_dictionary_url(dictionary_url: &Path, preload_dictionary: bool) -> Self {
        Self::new(DicdataStore::new(dictionary_url, preload_dictionary))
    }

    /// 標準の辞書で、読み（カタカナ）が `ruby` と同じ語（本家に無い。server の校正支援が活用の種類を調べる）
    pub fn standard_words(&mut self, ruby: &str) -> Vec<DicdataElement> {
        self.converter
            .dicdata_store
            .standard_words(ruby, &mut self.dicdata_store_state)
    }

    /// ユーザー辞書の、読み（カタカナ）が `ruby` と同じ語（本家に無い）
    pub fn user_words(&mut self, ruby: &str) -> Vec<DicdataElement> {
        self.converter
            .dicdata_store
            .user_words(ruby, &mut self.dicdata_store_state)
    }

    /// すぐ隣り合う 2 語の点数（ADR-037。本家に無い）。文章で見込みより多く続く組は正、少ない組は負、表に無い組は 0
    #[must_use]
    pub fn neighbor_value(&self, left: &DicdataElement, right: &DicdataElement) -> crate::PValue {
        self.converter
            .dicdata_store
            .get_neighbor_value(role(&left.word, left.rcid), role(&right.word, right.lcid))
    }

    /// `withoutDictionary()`
    #[must_use]
    pub fn without_dictionary() -> Self {
        Self::with_dictionary_url(Path::new("/dev/null"), false)
    }

    /// `defaultSpecialCandidateProviders`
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

    /// `zenzStatus`
    #[must_use]
    pub fn zenz_status(&self) -> &str {
        &self.zenz_status
    }

    /// `dicdataStore`（`converter.dicdataStore`）
    #[must_use]
    pub const fn dicdata_store(&self) -> &DicdataStore {
        &self.converter.dicdata_store
    }

    /// `dicdataStoreState`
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

    /// `createSession()`: 独立した変換状態を持つセッションを作成します。
    pub fn create_session(&mut self) -> ConversionSessionID {
        let session_id = ConversionSessionID {
            raw_value: unique_identifier(),
        };
        self.sessions
            .insert(session_id.clone(), ConversionSessionState::default());
        session_id
    }

    /// `removeSession(_:)`: 作成済みの変換セッションを破棄します。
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

    /// `withSession(_:operation:)`: 指定したセッションを有効にして同期処理を実行します。
    ///
    /// # Errors
    /// 未知のセッションのとき。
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

    /// `withScratchSession(_:)`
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

    /// `stopComposition()`: リセットする関数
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

    /// 起動時に読めなかったファイルを読み直し、置き換わったら途中結果を捨てる（ADR-062）
    pub(crate) fn reread_startup_files(&mut self) {
        if self
            .converter
            .dicdata_store
            .reread_startup_files(&mut self.dicdata_store_state, false)
        {
            self.discard_cached_conversions();
        }
    }

    /// 起動時に読めなかったファイルを、間隔を空けずに 1 回だけ読み直す（本家に無い。ADR-062）。
    /// 戻り値は、文字表を使ってよいか（読めた、または本当に無い）。偽の間にユーザー辞書を分けると、
    /// 全部の語が「書けない語」になる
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

    /// 辞書から作って覚えた途中結果（ラティス・予測・Zenzai のメモ）を捨てる
    pub(crate) fn discard_cached_conversions(&mut self) {
        for state in self.sessions.values_mut() {
            state.previous_input_data = None;
            state.lattice = Lattice::default();
            state.completed_data = None;
            state.zenzai_cache = None;
            state.stable_prediction_candidate_cache = None;
            state.left = None;
        }
        self.purge_zenzai_memoization_cache();
    }

    /// `purgeZenzaiMemoizationCache()`
    pub fn purge_zenzai_memoization_cache(&mut self) {
        self.zenzai_memoization_cache = Arc::new(ZenzaiMemoizationCache::default());
    }

    /// `zenzaiMemoizationCache`（同じ参照かどうかは `Arc::ptr_eq` で比べる）
    #[must_use]
    pub fn zenzai_memoization_cache(&self) -> &Arc<ZenzaiMemoizationCache> {
        &self.zenzai_memoization_cache
    }

    /// `getZenzaiPersonalization(mode:)`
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
        // INFALLIBLE: 同梱のトークナイザは必ず作れる（作れない環境では Swift の `ZenzTokenizer()` も停止する）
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

    /// `getModel(modelURL:)`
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

    /// `predictNextInputText(leftSideContext:composingText:count:minLength:maxEntropy:options:inputStyle:debugPossibleNexts:)`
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

    /// `experimentalRequestTypoCorrection(leftSideContext:composingText:options:inputStyle:config:)`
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
                // 元の `ZenzaiTypoGenerationCache` は参照型。取り出して使い、戻す。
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

    /// `latestExperimentalTypoCorrectionMetrics`
    #[must_use]
    pub fn latest_experimental_typo_correction_metrics(&self) -> ZenzaiTypoGenerationMetrics {
        self.current_session_state()
            .map(|state| state.zenzai_typo_cache.last_metrics.clone())
            .unwrap_or_default()
    }

    /// `setKeyboardLanguage(_:)`: 入力する言語が分かったらこの関数をなるべく早い段階で呼ぶ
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

    /// `importDynamicUserDictionary(_:shortcuts:)`: 動的ユーザ辞書を引数に与えたデータで上書きします。
    pub fn import_dynamic_user_dictionary(
        &mut self,
        dicdata: Vec<DicdataElement>,
        shortcuts: Vec<DicdataElement>,
    ) {
        self.dicdata_store_state
            .import_dynamic_user_dictionary(dicdata, shortcuts);
    }

    /// ユーザー辞書の語を、LOUDS のファイルに書ける語と書けない語に分ける（`DicdataStore` に委ねる）。
    #[must_use]
    pub fn split_user_dictionary_entries(
        &self,
        entries: Vec<DicdataElement>,
    ) -> (Vec<DicdataElement>, Vec<DicdataElement>) {
        self.converter
            .dicdata_store
            .split_user_dictionary_entries(entries)
    }

    /// ユーザー辞書を LOUDS の形で `directory` に書く（`DicdataStore` に委ねる）。
    ///
    /// # Errors
    /// ファイルの書き込みに失敗したとき。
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

    /// `updateUserDictionaryURL(_:forceReload:)`
    pub fn update_user_dictionary_url(&mut self, new_url: &Path, force_reload: bool) {
        self.dicdata_store_state
            .update_user_dictionary_url(new_url, force_reload);
    }

    /// `updateLearningConfig(_:)`
    pub fn update_learning_config(&mut self, new_config: LearningConfig) {
        self.dicdata_store_state.update_learning_config(new_config);
    }

    /// `setCompletedData(_:)`: 確定操作後、内部状態のキャッシュを変更する関数。
    pub fn set_completed_data(&mut self, candidate: Candidate) {
        self.update_current_session_state(|state| state.completed_data = Some(candidate));
    }

    /// `acceptPredictionCandidate(_:composingText:)`: 予測候補を未確定入力に受け入れる。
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

        // 前のキー入力の予測は先頭を決める前の文脈のものなので捨てる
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

    /// `updateLearningData(_:)`: 確定操作後、学習メモリをアップデートする関数。
    pub fn update_learning_data(&mut self, candidate: &Candidate) {
        let last_data = self
            .current_session_state()
            .and_then(|state| state.last_data.clone());
        self.dicdata_store_state
            .update_learning_data(candidate, last_data.as_ref());
        let new_last = candidate.data.last().cloned();
        self.update_current_session_state(|state| state.last_data = new_last);
    }

    /// `updateLearningData(_:with:)`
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

    /// `commitUpdateLearningData()`
    ///
    /// # Errors
    /// 学習を保存できないとき。
    pub fn commit_update_learning_data(&mut self) -> Result<(), LearningMemoryError> {
        self.dicdata_store_state.save_memory()
    }

    /// 忘却や期限切れで使わなくなった学習のファイルを消す（本家に無い。ADR-052）。
    /// 保存（`commit_update_learning_data`・`forget_memory`）が成功した後に呼ぶ。
    ///
    /// # Errors
    /// 学習のフォルダーを読めないとき、またはファイルを消せないとき。保存した内容は変わらない。
    pub fn remove_stale_learning_files(&mut self) -> std::io::Result<()> {
        self.dicdata_store_state.remove_stale_learning_files()
    }

    /// `forgetMemory(_:)`
    ///
    /// # Errors
    /// 長期記憶を書き直せないとき。
    pub fn forget_memory(&mut self, candidate: &Candidate) -> Result<(), LearningMemoryError> {
        self.dicdata_store_state.forget_memory(candidate)
    }

    /// 読みも同じものだけを忘れる（本家に無い。`forget_memory` は読みの違う同じ表記も忘れる）
    ///
    /// # Errors
    /// 長期記憶を書き直せないとき。
    pub fn forget_memory_of_reading(
        &mut self,
        candidate: &Candidate,
    ) -> Result<(), LearningMemoryError> {
        self.dicdata_store_state.forget_memory_of_reading(candidate)
    }

    /// `resetMemory()`
    ///
    /// # Errors
    /// 学習データを消せないとき。
    pub fn reset_memory(&mut self) -> std::io::Result<()> {
        self.dicdata_store_state.reset_memory()
    }

    /// `mergeCandidates(_:_:)`: 2つの連続する`Candidate`をマージする
    pub fn merge_candidates(&mut self, left: &Candidate, right: &Candidate) -> Candidate {
        self.converter.merge_candidates(left, right)
    }

    /// `getAppropriateActions(_:)`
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

    /// `ConversionResult` を空で返す
    pub(crate) fn empty_result() -> ConversionResult {
        ConversionResult::new(Vec::new(), Vec::new(), Vec::new(), Vec::new())
    }

    /// 辞書の置き場（テスト用）
    #[must_use]
    pub fn memory_url(&self) -> Option<PathBuf> {
        self.dicdata_store_state.memory_url()
    }
}
