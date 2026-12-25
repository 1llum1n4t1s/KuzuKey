//! `Zenz/ZenzContext.swift`

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use swift_utils::array_utils::common_prefix;
use swift_utils::string_utils::replacing_occurrences;

use super::super::PrefixConstraint;
use super::neural_runtime::{NeuralRuntimeContext, NeuralRuntimeModel, NeuralToken};
use super::zenz_candidate_evaluator::{
    CandidateEvaluationResult, ZenzEvaluationCache, ZenzEvaluationCacheKey,
};
use crate::conversion_algorithms::lattice::LatticeRange;
use crate::conversion_algorithms::registered_node::RegisteredNode;
use crate::converter_api::convert_request_options::ZenzaiVersionDependentMode;
use crate::converter_api::{Candidate, KeyboardLanguage};
use crate::dictionary_management::entry::DicdataElement;
use crate::input_management::composing_text::InputElement;

/// `Mutex` を、毒化していても使い続けて借りる（元の `NSLock` に毒化は無い）。
pub(crate) fn lock_ignoring_poison<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `enum ZenzError`
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ZenzError {
    CouldNotLoadModel { path: String },
    CouldNotLoadContext,
}

impl std::fmt::Display for ZenzError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CouldNotLoadContext => f.write_str("failed to load context"),
            Self::CouldNotLoadModel { path } => {
                write!(f, "could not load model weight at {path}")
            }
        }
    }
}

impl std::error::Error for ZenzError {}

/// `ZenzResolvedConversionCacheKey`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ZenzResolvedConversionCacheKey {
    pub input: Vec<InputElement>,
    pub convert_target: String,
    pub convert_target_cursor_position: Option<isize>,
    pub keyboard_language: KeyboardLanguage,
    pub version_dependent_config: ZenzaiVersionDependentMode,
    pub prefix_constraint: PrefixConstraint,
    pub inference_limit: isize,
}

/// `ZenzDraftConversionCacheKey`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ZenzDraftConversionCacheKey {
    pub input: Vec<InputElement>,
    pub convert_target: String,
    pub convert_target_cursor_position: Option<isize>,
    pub keyboard_language: KeyboardLanguage,
    pub version_dependent_config: ZenzaiVersionDependentMode,
    pub prefix_constraint: PrefixConstraint,
}

/// `ZenzDraftConversion`
#[derive(Clone, Debug)]
pub struct ZenzDraftConversion {
    pub result_prevs: Vec<RegisteredNode>,
    pub result_lattice_head: Arc<ZenzResolvedLatticeHead>,
}

/// `ZenzResolvedConversion`
#[derive(Clone, Debug)]
pub struct ZenzResolvedConversion {
    pub result_prevs: Vec<RegisteredNode>,
    pub result_lattice_head: Arc<ZenzResolvedLatticeHead>,
    pub prefix_constraint: PrefixConstraint,
    pub satisfying_candidate: Candidate,
}

/// `ZenzResolvedLatticeNode`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ZenzResolvedLatticeNode {
    pub data: DicdataElement,
    pub range: LatticeRange,
    /// [`LatticeNode`](crate::conversion_algorithms::LatticeNode) の同じ名前の印
    pub one_off_katakana: bool,
}

/// `ZenzResolvedLatticeHead`（不変。キャッシュ間で共有する）
#[derive(Debug)]
pub struct ZenzResolvedLatticeHead {
    pub nodes: Vec<ZenzResolvedLatticeNode>,
    pub fingerprint: u64,
}

impl ZenzResolvedLatticeHead {
    /// `init(nodes:)`（`fingerprint` は `nodes.hashValue`）
    #[must_use]
    pub fn new(nodes: Vec<ZenzResolvedLatticeNode>) -> Self {
        let mut hasher = DefaultHasher::new();
        nodes.hash(&mut hasher);
        Self {
            fingerprint: hasher.finish(),
            nodes,
        }
    }
}

/// LRU の 1 項目
struct Entry<V> {
    value: V,
    access_index: u64,
}

/// `entries.min(by: accessIndex)` のキー（`accessIndex` は一意なので一意に決まる）
fn oldest_key<K: Clone, V>(entries: &HashMap<K, Entry<V>>) -> Option<K> {
    entries
        .iter()
        .min_by(|a, b| a.1.access_index.cmp(&b.1.access_index))
        .map(|(key, _)| key.clone())
}

/// `ZenzResolvedConversionCache` と `ZenzDraftConversionCache` の共通部分
/// （どちらも「入れてから、上限を超えたら最も古いものを 1 つ捨てる」LRU）。
struct SharedHeadLruCache<K, V> {
    capacity: isize,
    state: Mutex<SharedHeadLruState<K, V>>,
}

struct SharedHeadLruState<K, V> {
    entries: HashMap<K, Entry<V>>,
    access_index: u64,
}

trait HasLatticeHead {
    fn head(&self) -> &Arc<ZenzResolvedLatticeHead>;
    fn set_head(&mut self, head: Arc<ZenzResolvedLatticeHead>);
}

impl HasLatticeHead for ZenzResolvedConversion {
    fn head(&self) -> &Arc<ZenzResolvedLatticeHead> {
        &self.result_lattice_head
    }
    fn set_head(&mut self, head: Arc<ZenzResolvedLatticeHead>) {
        self.result_lattice_head = head;
    }
}

impl HasLatticeHead for ZenzDraftConversion {
    fn head(&self) -> &Arc<ZenzResolvedLatticeHead> {
        &self.result_lattice_head
    }
    fn set_head(&mut self, head: Arc<ZenzResolvedLatticeHead>) {
        self.result_lattice_head = head;
    }
}

impl<K: Clone + Eq + Hash, V: Clone + HasLatticeHead> SharedHeadLruCache<K, V> {
    fn new(capacity: isize) -> Self {
        Self {
            capacity,
            state: Mutex::new(SharedHeadLruState {
                entries: HashMap::new(),
                access_index: 0,
            }),
        }
    }

    fn value(&self, key: &K) -> Option<V> {
        let mut state = lock_ignoring_poison(&self.state);
        state.access_index = state.access_index.wrapping_add(1);
        let access_index = state.access_index;
        let entry = state.entries.get_mut(key)?;
        entry.access_index = access_index;
        Some(entry.value.clone())
    }

    fn insert(&self, value: V, key: K) {
        let mut value = value;
        let mut state = lock_ignoring_poison(&self.state);
        // 逐次入力では最大辞書長を超えた後の先頭候補が同一になる。
        // 不変配列を既存entryと共有し、prefixごとの重複保持を避ける。
        let shared_head = state
            .entries
            .values()
            .map(|entry| entry.value.head())
            .find(|head| {
                head.fingerprint == value.head().fingerprint && head.nodes == value.head().nodes
            })
            .cloned();
        if let Some(shared_head) = shared_head {
            value.set_head(shared_head);
        }
        state.access_index = state.access_index.wrapping_add(1);
        let access_index = state.access_index;
        state.entries.insert(
            key,
            Entry {
                value,
                access_index,
            },
        );
        if isize::try_from(state.entries.len()).is_ok_and(|count| count > self.capacity)
            && let Some(oldest) = oldest_key(&state.entries)
        {
            state.entries.remove(&oldest);
        }
    }
}

/// `ZenzDraftConversionCache`（元は internal。同じ入力・制約から得た不変の draft 経路を共有する LRU）
pub struct ZenzDraftConversionCache {
    inner: SharedHeadLruCache<ZenzDraftConversionCacheKey, ZenzDraftConversion>,
}

impl ZenzDraftConversionCache {
    /// `init(capacity:)`
    #[must_use]
    pub fn new(capacity: isize) -> Self {
        Self {
            inner: SharedHeadLruCache::new(capacity),
        }
    }

    /// `value(for:)`
    #[must_use]
    pub fn value(&self, key: &ZenzDraftConversionCacheKey) -> Option<ZenzDraftConversion> {
        self.inner.value(key)
    }

    /// `insert(_:for:)`
    pub fn insert(&self, value: ZenzDraftConversion, key: ZenzDraftConversionCacheKey) {
        self.inner.insert(value, key);
    }
}

/// プロンプトのトークン列のキャッシュ（元は `NSCache<NSString, ZenzTokenArrayBox>` で `countLimit` = 128）。
///
/// `NSCache` は上限を超えたときに何を捨てるかが未規定なので、ここでは最も長く使われていないものを捨てる。
struct PromptTokenCache {
    capacity: isize,
    entries: HashMap<String, Entry<Vec<NeuralToken>>>,
    access_index: u64,
}

/// 1 つの `KanaKanjiConverter` 内で再利用する Zenzai のメモ化キャッシュ。
///
/// モデルや native context とは所有者を分け、別 Converter 間では共有しない。一方、
/// `stopComposition()` は入力中の状態だけを終了する API なので、このキャッシュは composition を跨いで保持する。
pub struct ZenzaiMemoizationCache {
    evaluation_cache: ZenzEvaluationCache,
    resolved_conversion_cache:
        SharedHeadLruCache<ZenzResolvedConversionCacheKey, ZenzResolvedConversion>,
    draft_conversion_cache: ZenzDraftConversionCache,
    evaluation_prompt_token_cache: Mutex<PromptTokenCache>,
}

impl Default for ZenzaiMemoizationCache {
    fn default() -> Self {
        Self::new(256, 64, 128, 128)
    }
}

impl ZenzaiMemoizationCache {
    /// `init(evaluationCapacity:resolvedConversionCapacity:draftConversionCapacity:promptTokenCapacity:)`
    /// （既定値 256, 64, 128, 128 は [`Default`]）
    #[must_use]
    pub fn new(
        evaluation_capacity: isize,
        resolved_conversion_capacity: isize,
        draft_conversion_capacity: isize,
        prompt_token_capacity: isize,
    ) -> Self {
        Self {
            evaluation_cache: ZenzEvaluationCache::new(evaluation_capacity),
            resolved_conversion_cache: SharedHeadLruCache::new(resolved_conversion_capacity),
            draft_conversion_cache: ZenzDraftConversionCache::new(draft_conversion_capacity),
            evaluation_prompt_token_cache: Mutex::new(PromptTokenCache {
                capacity: prompt_token_capacity,
                entries: HashMap::new(),
                access_index: 0,
            }),
        }
    }

    /// `cachedEvaluation(for:)`
    #[must_use]
    pub fn cached_evaluation(
        &self,
        key: &ZenzEvaluationCacheKey,
    ) -> Option<CandidateEvaluationResult> {
        self.evaluation_cache.value(key)
    }

    /// `cacheEvaluation(_:for:)`
    pub fn cache_evaluation(&self, result: CandidateEvaluationResult, key: ZenzEvaluationCacheKey) {
        self.evaluation_cache.insert(result, key);
    }

    /// `cachedResolvedConversion(for:)`
    #[must_use]
    pub fn cached_resolved_conversion(
        &self,
        key: &ZenzResolvedConversionCacheKey,
    ) -> Option<ZenzResolvedConversion> {
        self.resolved_conversion_cache.value(key)
    }

    /// `cacheResolvedConversion(_:for:)`
    pub fn cache_resolved_conversion(
        &self,
        value: ZenzResolvedConversion,
        key: ZenzResolvedConversionCacheKey,
    ) {
        self.resolved_conversion_cache.insert(value, key);
    }

    /// `cachedDraftConversion(for:)`
    #[must_use]
    pub fn cached_draft_conversion(
        &self,
        key: &ZenzDraftConversionCacheKey,
    ) -> Option<ZenzDraftConversion> {
        self.draft_conversion_cache.value(key)
    }

    /// `cacheDraftConversion(_:for:)`
    pub fn cache_draft_conversion(
        &self,
        value: ZenzDraftConversion,
        key: ZenzDraftConversionCacheKey,
    ) {
        self.draft_conversion_cache.insert(value, key);
    }

    /// `cachedEvaluationPromptTokens(for:)`
    #[must_use]
    pub fn cached_evaluation_prompt_tokens(&self, prompt: &str) -> Option<Vec<NeuralToken>> {
        let mut cache = lock_ignoring_poison(&self.evaluation_prompt_token_cache);
        cache.access_index = cache.access_index.wrapping_add(1);
        let access_index = cache.access_index;
        let entry = cache.entries.get_mut(prompt)?;
        entry.access_index = access_index;
        Some(entry.value.clone())
    }

    /// `cacheEvaluationPromptTokens(_:for:)`
    pub fn cache_evaluation_prompt_tokens(&self, tokens: Vec<NeuralToken>, prompt: &str) {
        let mut cache = lock_ignoring_poison(&self.evaluation_prompt_token_cache);
        cache.access_index = cache.access_index.wrapping_add(1);
        let access_index = cache.access_index;
        cache.entries.insert(
            prompt.to_string(),
            Entry {
                value: tokens,
                access_index,
            },
        );
        // `NSCache.countLimit`（0 は無制限）。超えたら最も古いものを捨てる。
        while cache.capacity > 0
            && isize::try_from(cache.entries.len()).is_ok_and(|count| count > cache.capacity)
        {
            let Some(oldest) = oldest_key(&cache.entries) else {
                break;
            };
            cache.entries.remove(&oldest);
        }
    }
}

/// 同時に強参照するモデルを 1 個に制限する、プロセス共通のモデルキャッシュ（元は `NSCache`、`countLimit` = 1）。
///
/// 呼び出し側の `ZenzContext` もモデルを強参照するため、使用中のモデルが解放されることはない。
static SHARED_MODEL_CACHE: Mutex<Option<(String, Arc<NeuralRuntimeModel>)>> = Mutex::new(None);

fn shared_model(path: &str) -> Result<Arc<NeuralRuntimeModel>, ZenzError> {
    let mut cache = lock_ignoring_poison(&SHARED_MODEL_CACHE);
    if let Some((cached_path, model)) = cache.as_ref()
        && cached_path == path
    {
        return Ok(Arc::clone(model));
    }
    let model = Arc::new(NeuralRuntimeModel::new(path)?);
    *cache = Some((path.to_string(), Arc::clone(&model)));
    Ok(model)
}

/// `ZenzContext`
pub struct ZenzContext {
    shared_model: Arc<NeuralRuntimeModel>,
    context: NeuralRuntimeContext,
    prev_input_by_seq: HashMap<i32, Vec<NeuralToken>>,
}

impl ZenzContext {
    const EVAL_SEQ_ID: i32 = 0;
    const INPUT_PREDICTION_SEQ_ID: i32 = 1;
    /// 打鍵ごとの推論に使うスレッド数の上限。
    const INTERACTIVE_THREAD_LIMIT: isize = 4;

    /// 対話的な推論に使う CPU スレッド数を実行環境のトポロジーから決定する。
    ///
    /// Windows には「最高性能クラスタの物理コア数」の取得が無い（元は Darwin だけ）ので、論理 CPU 数だけで決める。
    /// 本家の上限（8）より小さい 4 までにする。ほかのアプリが CPU を使っているとき、スレッドを増やすほど
    /// 待ち合わせが長くなって打鍵ごとの変換が極端に遅くなる（ADR-050）。
    fn inference_thread_count() -> i32 {
        let active_processor_count = std::thread::available_parallelism().map_or(1, usize::from);
        let active_processor_count = isize::try_from(active_processor_count).unwrap_or(isize::MAX);
        let count = Self::select_inference_thread_count(active_processor_count.max(1), None)
            .min(Self::INTERACTIVE_THREAD_LIMIT);
        i32::try_from(count).unwrap_or(i32::MAX)
    }

    /// `selectInferenceThreadCount(activeProcessorCount:performanceCoreCount:)`
    #[must_use]
    pub fn select_inference_thread_count(
        active_processor_count: isize,
        performance_core_count: Option<isize>,
    ) -> isize {
        let active_processor_count = active_processor_count.max(1);
        if let Some(performance_core_count) = performance_core_count
            && performance_core_count > 0
            && performance_core_count <= active_processor_count
        {
            return performance_core_count;
        }
        let reserved_processor_count = if active_processor_count >= 8 {
            2
        } else if active_processor_count >= 4 {
            1
        } else {
            0
        };
        (active_processor_count - reserved_processor_count).clamp(1, 8)
    }

    /// `createContext(path:)`
    ///
    /// # Errors
    /// モデルまたは context を作れないとき。
    pub fn create_context(path: &str) -> Result<Self, ZenzError> {
        let shared_model = shared_model(path)?;
        let context = shared_model.make_context(Self::inference_thread_count())?;
        Ok(Self {
            shared_model,
            context,
            prev_input_by_seq: HashMap::new(),
        })
    }

    /// `resetContext()`
    ///
    /// # Errors
    /// context を作れないとき。
    pub fn reset_context(&mut self) -> Result<(), ZenzError> {
        self.context = self
            .shared_model
            .make_context(Self::inference_thread_count())?;
        self.prev_input_by_seq = HashMap::new();
        Ok(())
    }

    /// `getLogits(tokens:logits_start_index:seqId:)`。成功なら `logits_start_index` 番目以降の各トークンの出力行。
    fn get_logits(
        &mut self,
        tokens: &[NeuralToken],
        logits_start_index: usize,
        seq_id: i32,
    ) -> Option<Vec<f32>> {
        let current_prev_input = self
            .prev_input_by_seq
            .get(&seq_id)
            .cloned()
            .unwrap_or_default();
        let mut effective_prev_input = current_prev_input.clone();

        // Try to copy KV cache from the other sequence if it gives a longer prefix match.
        let other_seq_id = if seq_id == Self::EVAL_SEQ_ID {
            Some(Self::INPUT_PREDICTION_SEQ_ID)
        } else if seq_id == Self::INPUT_PREDICTION_SEQ_ID {
            Some(Self::EVAL_SEQ_ID)
        } else {
            None
        };
        if let Some(other_seq_id) = other_seq_id
            && let Some(other_prev_input) = self.prev_input_by_seq.get(&other_seq_id).cloned()
        {
            let current_prefix = common_prefix(&current_prev_input, tokens).len();
            let other_prefix = common_prefix(&other_prev_input, tokens).len();
            if other_prefix > current_prefix {
                let copied_prefix_count = other_prefix.min(logits_start_index);
                if copied_prefix_count > 0 {
                    self.context.remove_sequence(seq_id, 0);
                    self.context.copy_sequence(
                        other_seq_id,
                        seq_id,
                        i32::try_from(copied_prefix_count).unwrap_or(i32::MAX),
                    );
                    effective_prev_input = other_prev_input;
                }
            }
        }

        // Manage KV cache: remove entries that differ from previous input
        let common_tokens = common_prefix(&effective_prev_input, tokens);
        swift_utils::debug!(
            "pos max:",
            self.context.sequence_position(seq_id),
            "prevInput count:",
            effective_prev_input.len(),
            "tokens count:",
            tokens.len()
        );
        // Remove KV cache from position commonTokens.count onwards to recompute divergent part
        let prefix_cache_count = common_tokens.len().min(logits_start_index);
        self.context.remove_sequence(
            seq_id,
            i32::try_from(prefix_cache_count).unwrap_or(i32::MAX),
        );
        swift_utils::debug!(
            "new pos max:",
            self.context.sequence_position(seq_id),
            "commonTokens:",
            common_tokens.len()
        );
        let remaining = tokens.get(prefix_cache_count..).unwrap_or_default();
        let Some(logits) = self.context.decode(
            remaining,
            prefix_cache_count,
            seq_id,
            logits_start_index - prefix_cache_count,
        ) else {
            swift_utils::debug!("Neural backend decode failed");
            // KV は切り詰めた後なので、記録も合わせる。古い列のままだと次の位置が飛び、失敗し続ける（ADR-055）
            self.prev_input_by_seq.insert(
                seq_id,
                tokens
                    .get(..prefix_cache_count)
                    .unwrap_or_default()
                    .to_vec(),
            );
            return None;
        };
        // update cached input for next call (for KV cache management)
        self.prev_input_by_seq.insert(seq_id, tokens.to_vec());
        Some(logits)
    }

    /// `normalizeForModel(_:)`
    #[must_use]
    pub fn normalize_for_model(&self, text: &str) -> String {
        Self::preprocess_text(text)
    }

    /// `encodeEvaluationPrompt(_:memoizationCache:)`
    pub fn encode_evaluation_prompt(
        &self,
        prompt: &str,
        memoization_cache: &ZenzaiMemoizationCache,
    ) -> Vec<NeuralToken> {
        if let Some(cached) = memoization_cache.cached_evaluation_prompt_tokens(prompt) {
            return cached;
        }
        let tokens = self.encode(prompt, true, false);
        memoization_cache.cache_evaluation_prompt_tokens(tokens.clone(), prompt);
        tokens
    }

    /// `encode(_:addBOS:addEOS:)`
    #[must_use]
    pub fn encode(&self, text: &str, add_bos: bool, add_eos: bool) -> Vec<NeuralToken> {
        self.tokenize(&Self::preprocess_text(text), add_bos, add_eos)
    }

    /// `encodeRaw(_:addBOS:addEOS:)`
    #[must_use]
    pub fn encode_raw(&self, text: &str, add_bos: bool, add_eos: bool) -> Vec<NeuralToken> {
        self.tokenize(text, add_bos, add_eos)
    }

    /// `evaluationLogits(tokens:startOffset:)`
    pub fn evaluation_logits(
        &mut self,
        tokens: &[NeuralToken],
        start_offset: usize,
    ) -> Option<Vec<f32>> {
        self.get_logits(tokens, start_offset, Self::EVAL_SEQ_ID)
    }

    /// `inputPredictionLogits(tokens:startOffset:)`
    pub fn input_prediction_logits(
        &mut self,
        tokens: &[NeuralToken],
        start_offset: usize,
    ) -> Option<Vec<f32>> {
        self.get_logits(tokens, start_offset, Self::INPUT_PREDICTION_SEQ_ID)
    }

    /// `vocabSize`
    #[must_use]
    pub fn vocab_size(&self) -> usize {
        self.shared_model.vocabulary_size()
    }

    /// `eosToken`
    #[must_use]
    pub fn eos_token(&self) -> NeuralToken {
        self.shared_model.eos()
    }

    /// `decodeTokens(_:)`（UTF-8 として読めなければ空文字列）
    #[must_use]
    pub fn decode_tokens(&self, tokens: &[NeuralToken]) -> String {
        let bytes: Vec<u8> = tokens
            .iter()
            .flat_map(|token| self.token_to_piece(*token))
            .collect();
        String::from_utf8(bytes).unwrap_or_default()
    }

    /// replace space into ideographic space (　) for zenz tokenizer
    /// replace newline into null for zenz tokenizer
    fn preprocess_text(text: &str) -> String {
        replacing_occurrences(&replacing_occurrences(text, " ", "\u{3000}"), "\n", "")
    }

    fn tokenize(&self, text: &str, add_bos: bool, add_eos: bool) -> Vec<NeuralToken> {
        let mut swift_tokens = self
            .shared_model
            .tokenize(text, add_bos)
            .unwrap_or_else(|| vec![self.shared_model.bos()]);
        if add_eos {
            swift_tokens.push(self.shared_model.eos());
        }
        swift_tokens
    }

    /// `tokenToPiece(token:)`。終端の NUL を含まない。
    #[must_use]
    pub fn token_to_piece(&self, token: NeuralToken) -> Vec<u8> {
        self.shared_model.token_piece(token)
    }
}

#[cfg(all(test, feature = "zenzai"))]
mod tests {
    use super::*;

    /// `cargo test -p kana-kanji-converter --features zenzai-cpu --lib after_a_failed -- --ignored`
    #[test]
    #[ignore = "Zenzai のモデルが要る"]
    fn decodes_again_after_a_failed_decode() {
        let path = std::env::var("KUZUKEY_ZENZ_GGUF").expect("KUZUKEY_ZENZ_GGUF");
        let mut context = ZenzContext::create_context(&path).expect("context を作れない");
        let tokens = vec![243; 20];
        assert!(context.get_logits(&tokens[..10], 9, 0).is_some());
        // 上限を超える長さは失敗する。KV は共通の先頭 4 トークンまで切り詰められる
        let too_long = [&tokens[..4], &[285; 600]].concat();
        assert!(context.get_logits(&too_long, 603, 0).is_none());
        assert!(context.get_logits(&tokens, 19, 0).is_some());
    }
}
