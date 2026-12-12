//! `Zenz/ZenzaiTypoCandidateGenerator.swift`
//!
//! 参照型（`final class`）の `ZenzaiTypoLMState`・`ZenzaiTypoLMDistribution` は `Arc` と `Mutex` で共有する。
//! Swift の `Dictionary`・`Set` の列挙順は実行ごとに変わるが、結果の順序に効く所は元も並べ替えている。
//! 並べ替えの同点は安定ソート（Swift の `sort` も実質安定）で、辞書の順は入れた順（ADR-010）にする。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use efficient_ngram::{EfficientNGram, ZenzTokenizer};
use indexmap::IndexMap;
use swift_utils::array_utils::has_suffix;
use swift_utils::character::swift_lowercased;
use swift_utils::{Character, StringUtils, characters, nfc};

use super::fixed_size_heap::FixedSizeHeap;
use super::heap::HeapOrd;
use super::stable_sorted_by;
use super::zenz_compatible_input_language_model_context::{
    NGramContext, ZenzCompatibleInputLanguageModelContext,
};
use super::zenz_context::lock_ignoring_poison;
use super::zenz_prompt_builder::ZenzPromptBuilder;
use crate::input_management::input_table::{KeyElement, ValueElement};
use crate::input_management::{
    ComposingText, InputPiece, InputStyle, InputStyleManager, InputTable, InputTableID,
};

use super::super::super::trap::at_ref;

/// `ExperimentalTypoCorrectionConfig.NGramLanguageModel`
#[derive(Clone, Debug, PartialEq)]
pub struct NGramLanguageModel {
    /// 学習済み marisa ファイル群のプレフィックス（例: `/path/to/lm` または `/path/to/lm_`）
    pub prefix: String,
    /// n-gram の n
    pub n: isize,
    /// Kneser-Ney の割引係数
    pub d: f64,
}

impl NGramLanguageModel {
    /// `init(prefix:n:d:)`（既定は `n = 5`・`d = 0.75`）
    #[must_use]
    pub fn new(prefix: String, n: isize, d: f64) -> Self {
        Self { prefix, n, d }
    }

    /// `init(prefix:)`
    #[must_use]
    pub fn with_prefix(prefix: String) -> Self {
        Self::new(prefix, 5, 0.75)
    }
}

/// `ExperimentalTypoCorrectionConfig.LanguageModel`
#[derive(Clone, Debug, PartialEq, Default)]
pub enum TypoCorrectionLanguageModel {
    /// Zenz (llama) を利用して確率を評価する
    #[default]
    Zenz,
    /// 学習済み n-gram モデルを利用して確率を評価する
    Ngram(NGramLanguageModel),
}

/// `ExperimentalTypoCorrectionConfig`
#[derive(Clone, Debug, PartialEq)]
pub struct ExperimentalTypoCorrectionConfig {
    pub language_model: TypoCorrectionLanguageModel,
    pub beam_size: isize,
    pub top_k: isize,
    pub n_best: isize,
    pub max_steps: Option<isize>,
    /// 1文字置換のチャネルコスト
    pub alpha: f32,
    /// 1文字脱落（観測文字のスキップ）のチャネルコスト
    pub beta: f32,
    /// 隣接2文字の転置のチャネルコスト
    pub gamma: f32,
    /// テスト・診断時だけ探索量を収集する
    pub collects_performance_metrics: bool,
    /// 増分 checkpoint との完全一致を検証するテストでのみ false にする
    pub uses_incremental_checkpoint: bool,
}

impl ExperimentalTypoCorrectionConfig {
    /// `init(languageModel:beamSize:topK:nBest:maxSteps:alpha:beta:gamma:)`
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "Swift の初期化子と同じ引数を同じ順で受ける"
    )]
    pub fn new(
        language_model: TypoCorrectionLanguageModel,
        beam_size: isize,
        top_k: isize,
        n_best: isize,
        max_steps: Option<isize>,
        alpha: f32,
        beta: f32,
        gamma: f32,
    ) -> Self {
        Self {
            language_model,
            beam_size: beam_size.max(1),
            top_k: top_k.max(1),
            n_best: n_best.max(1),
            max_steps,
            alpha,
            beta,
            gamma,
            collects_performance_metrics: false,
            uses_incremental_checkpoint: true,
        }
    }
}

impl Default for ExperimentalTypoCorrectionConfig {
    fn default() -> Self {
        Self::new(
            TypoCorrectionLanguageModel::Zenz,
            32,
            64,
            5,
            None,
            2.0,
            3.0,
            2.0,
        )
    }
}

/// `ZenzaiTypoCandidate`: typo探索の最終出力候補
#[derive(Clone, Debug, PartialEq)]
pub struct ZenzaiTypoCandidate {
    /// 訂正後の入力列（入力チャネル側）
    pub corrected_input: String,
    /// `InputTable` 適用後の表示文字列（変換チャネル側）
    pub converted_text: String,
    /// 総合スコア。`lmScore - channelCost`
    pub score: f32,
    /// 言語モデルの対数確率スコア
    pub lm_score: f32,
    /// typoチャネル由来の累積コスト
    pub channel_cost: f32,
    /// best候補比の相対重み
    pub prominence: f32,
}

/// `ZenzaiTypoGenerationMetrics`: typo探索1回分の仕事量を表す診断値
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ZenzaiTypoGenerationMetrics {
    pub input_element_count: usize,
    pub step_count: usize,
    pub peak_beam_size: usize,
    pub expanded_hypothesis_count: usize,
    pub beam_pruned_hypothesis_count: usize,
    pub upper_bound_pruned_hypothesis_count: usize,
    pub lm_request_count: usize,
    pub lm_cache_hit_count: usize,
    pub lm_evaluation_count: usize,
    pub lm_cache_entry_count: usize,
}

/// 同じ有限履歴またはtoken prefixから得た次token分布と、その派生計算を共有する。
#[derive(Debug)]
struct ZenzaiTypoLMDistribution {
    next_log_probs: Vec<f32>,
    derived: Mutex<DistributionDerived>,
}

#[derive(Debug, Default)]
struct DistributionDerived {
    pending_proxy_log_probs: HashMap<String, f32>,
    top_characters: HashMap<isize, Vec<Character>>,
}

impl ZenzaiTypoLMDistribution {
    fn new(next_log_probs: Vec<f32>) -> Self {
        Self {
            next_log_probs,
            derived: Mutex::new(DistributionDerived::default()),
        }
    }
}

/// token prefixを共有するLM状態。仮説は配列キーではなくこのノードを直接参照する。
#[derive(Debug)]
struct ZenzaiTypoLMState {
    emitted_token_ids: Vec<i64>,
    links: Mutex<LMStateLinks>,
}

#[derive(Debug, Default)]
struct LMStateLinks {
    distribution: Option<Arc<ZenzaiTypoLMDistribution>>,
    children: HashMap<i64, Arc<ZenzaiTypoLMState>>,
}

impl ZenzaiTypoLMState {
    fn new(emitted_token_ids: Vec<i64>) -> Arc<Self> {
        Arc::new(Self {
            emitted_token_ids,
            links: Mutex::new(LMStateLinks::default()),
        })
    }

    fn distribution(&self) -> Option<Arc<ZenzaiTypoLMDistribution>> {
        lock_ignoring_poison(&self.links).distribution.clone()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ZenzaiTypoInputTransitionKey {
    pending: String,
    new_character: Character,
}

#[derive(Clone, Debug)]
struct ZenzaiTypoInputTransitionValue {
    emitted: String,
    pending: String,
}

#[derive(Clone, Debug)]
struct ZenzaiTypoGeneratorState {
    pending: String,
    prev_input_piece: Option<InputPiece>,
    proxy_logp: f32,
}

#[derive(Clone, Debug)]
struct ZenzaiTypoHypothesis {
    corrected_input: String,
    emitted_text: String,
    emitted_lm_state: Arc<ZenzaiTypoLMState>,
    j: usize,
    prev_emitted_char: Option<Character>,
    score: f32,
    lm_score: f32,
    channel_cost: f32,
    generator_state: Option<ZenzaiTypoGeneratorState>,
}

#[derive(Clone, Debug)]
struct ZenzaiTypoIncrementalCheckpoint {
    prompt: String,
    input_style: InputStyle,
    config: ExperimentalTypoCorrectionConfig,
    observed_input_pieces: Vec<InputPiece>,
    observed_characters: Vec<Character>,
    beam: Vec<ZenzaiTypoHypothesis>,
    completed_step_count: usize,
}

/// セッション跨ぎで typo 探索のLM補助キャッシュを保持するコンテナ。
#[derive(Clone, Debug)]
pub struct ZenzaiTypoGenerationCache {
    prompt: String,
    prompt_token_ids: Vec<i64>,
    vocab_size: usize,
    lm_root_state: Arc<ZenzaiTypoLMState>,
    lm_cached_distribution_count: usize,
    encode_cache: HashMap<String, Vec<i64>>,
    token_char_cache: HashMap<i64, Option<Character>>,
    cached_input_style: Option<InputStyle>,
    input_transition_cache: HashMap<ZenzaiTypoInputTransitionKey, ZenzaiTypoInputTransitionValue>,
    pending_first_token_ids_cache: HashMap<String, Vec<i64>>,
    finite_history_cache_namespace: Option<String>,
    finite_history_distributions: HashMap<Vec<i64>, Arc<ZenzaiTypoLMDistribution>>,
    incremental_checkpoint: Option<ZenzaiTypoIncrementalCheckpoint>,
    pub last_metrics: ZenzaiTypoGenerationMetrics,
}

impl Default for ZenzaiTypoGenerationCache {
    fn default() -> Self {
        Self {
            prompt: String::new(),
            prompt_token_ids: Vec::new(),
            vocab_size: 0,
            lm_root_state: ZenzaiTypoLMState::new(Vec::new()),
            lm_cached_distribution_count: 0,
            encode_cache: HashMap::new(),
            token_char_cache: HashMap::new(),
            cached_input_style: None,
            input_transition_cache: HashMap::new(),
            pending_first_token_ids_cache: HashMap::new(),
            finite_history_cache_namespace: None,
            finite_history_distributions: HashMap::new(),
            incremental_checkpoint: None,
            last_metrics: ZenzaiTypoGenerationMetrics::default(),
        }
    }
}

impl ZenzaiTypoGenerationCache {
    /// `invalidateAll()`
    pub fn invalidate_all(&mut self) {
        self.prompt = String::new();
        self.prompt_token_ids = Vec::new();
        self.vocab_size = 0;
        self.lm_root_state = ZenzaiTypoLMState::new(Vec::new());
        self.lm_cached_distribution_count = 0;
        self.encode_cache = HashMap::new();
        self.token_char_cache = HashMap::new();
        self.cached_input_style = None;
        self.input_transition_cache = HashMap::new();
        self.pending_first_token_ids_cache = HashMap::new();
        self.finite_history_cache_namespace = None;
        self.finite_history_distributions = HashMap::new();
        self.incremental_checkpoint = None;
    }

    /// `invalidateForModelChange()`
    pub fn invalidate_for_model_change(&mut self) {
        self.lm_root_state = ZenzaiTypoLMState::new(Vec::new());
        self.lm_cached_distribution_count = 0;
        self.encode_cache = HashMap::new();
        self.token_char_cache = HashMap::new();
        self.pending_first_token_ids_cache = HashMap::new();
        self.finite_history_cache_namespace = None;
        self.finite_history_distributions = HashMap::new();
        self.incremental_checkpoint = None;
    }
}

/// n-gram 言語モデルのロード結果をセッション単位で再利用するためのコンテナ。
#[derive(Clone, Debug)]
pub struct NGramCache {
    model: Option<EfficientNGram>,
    resolved_prefix: Option<String>,
    n: isize,
    d: f64,
    load_attempted: bool,
}

impl Default for NGramCache {
    fn default() -> Self {
        Self {
            model: None,
            resolved_prefix: None,
            n: 5,
            d: 0.75,
            load_attempted: false,
        }
    }
}

/// キー配置ごとの近傍分布を表すトポロジー。
struct KeyTopology {
    neighbor_distances_by_character: HashMap<Character, HashMap<Character, f32>>,
}

fn character_of(text: &str) -> Character {
    // INFALLIBLE: 呼び出し側は 1 文字の定数だけを渡す。
    Character::new(text).unwrap_or_else(|| Character::from_char(' '))
}

/// 文字（`Character`）の `<`（正規化した Unicode スカラー値の辞書順）
fn character_less(a: &Character, b: &Character) -> bool {
    nfc(a.as_str()) < nfc(b.as_str())
}

/// 文字列の `<`
fn string_less(a: &str, b: &str) -> bool {
    nfc(a) < nfc(b)
}

/// 文字列の `==`（正準等価）
fn same_string(a: &str, b: &str) -> bool {
    a == b || nfc(a) == nfc(b)
}

fn join(chars: &[Character]) -> String {
    chars.iter().map(Character::as_str).collect()
}

impl KeyTopology {
    fn neighbor_distances(&self, character: &Character) -> Option<&HashMap<Character, f32>> {
        self.neighbor_distances_by_character.get(character)
    }

    /// magic keyboardの配置を基にしたQWERTY近傍座標。単位距離はキー間隔1つ分。
    fn mac_os_standard_qwerty() -> &'static Self {
        static TOPOLOGY: OnceLock<KeyTopology> = OnceLock::new();
        TOPOLOGY.get_or_init(|| {
            let mut coordinates: Vec<(&str, (f32, f32))> = Vec::new();
            for (key, x) in [
                ("1", -1.0_f32),
                ("2", 0.25),
                ("3", 1.25),
                ("4", 2.25),
                ("5", 3.25),
                ("6", 4.25),
                ("7", 5.25),
                ("8", 6.25),
                ("9", 7.25),
                ("0", 8.25),
                ("-", 9.25),
                ("^", 10.25),
            ] {
                coordinates.push((key, (x, 0.0)));
            }
            for (key, x) in [
                ("q", 0.0_f32),
                ("w", 1.0),
                ("e", 2.0),
                ("r", 3.0),
                ("t", 4.0),
                ("y", 5.0),
                ("u", 6.0),
                ("i", 7.0),
                ("o", 8.0),
                ("p", 9.0),
                ("@", 10.0),
                ("[", 11.0),
            ] {
                coordinates.push((key, (x, 1.0)));
            }
            for (key, x) in [
                ("a", 0.25_f32),
                ("s", 1.25),
                ("d", 2.25),
                ("f", 3.25),
                ("g", 4.25),
                ("h", 5.25),
                ("j", 6.25),
                ("k", 7.25),
                ("l", 8.25),
                (";", 9.25),
                ("]", 10.25),
            ] {
                coordinates.push((key, (x, 2.0)));
            }
            for (key, x) in [
                ("z", 0.8_f32),
                ("x", 1.8),
                ("c", 2.8),
                ("v", 3.8),
                ("b", 4.8),
                ("n", 5.8),
                ("m", 6.8),
                (",", 7.8),
                (".", 8.8),
                ("/", 9.8),
                ("_", 10.8),
            ] {
                coordinates.push((key, (x, 3.0)));
            }
            Self::from_coordinates(&coordinates)
        })
    }

    /// iOSのフルキーボード配置を基にしたQWERTY近傍座標。単位距離はキー間隔1つ分。Macと比べて横幅が狭く、縦幅が広い。
    fn ios_standard_qwerty() -> &'static Self {
        static TOPOLOGY: OnceLock<KeyTopology> = OnceLock::new();
        TOPOLOGY.get_or_init(|| {
            let mut coordinates: Vec<(&str, (f32, f32))> = Vec::new();
            for (key, x) in [
                ("q", 0.0_f32),
                ("w", 1.0),
                ("e", 2.0),
                ("r", 3.0),
                ("t", 4.0),
                ("y", 5.0),
                ("u", 6.0),
                ("i", 7.0),
                ("o", 8.0),
                ("p", 9.0),
            ] {
                coordinates.push((key, (x, 1.0)));
            }
            for (key, x) in [
                ("a", 0.5_f32),
                ("s", 1.5),
                ("d", 2.5),
                ("f", 3.5),
                ("g", 4.5),
                ("h", 5.5),
                ("j", 6.5),
                ("k", 7.5),
                ("l", 8.5),
            ] {
                coordinates.push((key, (x, 2.5)));
            }
            for (key, x) in [
                ("z", 1.5_f32),
                ("x", 2.5),
                ("c", 3.5),
                ("v", 4.5),
                ("b", 5.5),
                ("n", 6.5),
                ("m", 7.5),
            ] {
                coordinates.push((key, (x, 4.0)));
            }
            Self::from_coordinates(&coordinates)
        })
    }

    fn ios_standard_flick_tenkey() -> &'static Self {
        static TOPOLOGY: OnceLock<KeyTopology> = OnceLock::new();
        TOPOLOGY.get_or_init(|| {
            Self::from_tenkey_groups(&[
                "アイウエオ",
                "カキクケコ",
                "ガギグゲゴ",
                "サシスセソ",
                "ザジズゼゾ",
                "タチツテト",
                "ダヂヅデド",
                "ナニヌネノ",
                "ハヒフヘホ",
                "バビブベボ",
                "パピプペポ",
                "マミムメモ",
                "ヤユヨ",
                "ャュョ",
                "ラリルレロ",
                "ワヲンー",
            ])
        })
    }

    /// `buildCoordinateNeighborSets` と `buildCoordinateNeighborDistances`（近傍の最大距離は 1.65）
    fn from_coordinates(coordinates: &[(&str, (f32, f32))]) -> Self {
        let neighbor_max_distance: f32 = 1.65;
        let points: Vec<(Character, (f32, f32))> = coordinates
            .iter()
            .map(|(key, point)| (character_of(key), *point))
            .collect();
        let mut result: HashMap<Character, HashMap<Character, f32>> = HashMap::new();
        for (source, source_point) in &points {
            let mut map: HashMap<Character, f32> = HashMap::new();
            for (target, target_point) in &points {
                if target == source {
                    continue;
                }
                let dx = source_point.0 - target_point.0;
                let dy = source_point.1 - target_point.1;
                let distance = (dx * dx + dy * dy).sqrt();
                if distance <= neighbor_max_distance {
                    // `coordinateDistance` は同じ座標から同じ式で距離を計算する
                    map.insert(target.clone(), distance);
                }
            }
            if !map.is_empty() {
                result.insert(source.clone(), map);
            }
        }
        Self {
            neighbor_distances_by_character: result,
        }
    }

    /// `buildTenkeyNeighborDistances`
    fn from_tenkey_groups(groups: &[&str]) -> Self {
        let mut result: HashMap<Character, HashMap<Character, f32>> = HashMap::new();
        for group in groups {
            let chars = characters(group);
            for c in &chars {
                let mut neighbors: HashMap<Character, f32> = HashMap::new();
                for other in &chars {
                    if other != c {
                        neighbors.insert(other.clone(), 1.0);
                    }
                }
                result.insert(c.clone(), neighbors);
            }
        }
        Self {
            neighbor_distances_by_character: result,
        }
    }
}

/// 観測入力をどこから組み立てるかを示す種別。
#[derive(Clone, Copy, PartialEq, Eq)]
enum ObservedSource {
    /// 画面上の変換対象文字列を使う（direct/tenkey向け）
    ConvertTarget,
    /// InputPiece列から組み立てる（roman/mapped向け）
    ComposingInput,
}

/// 実行時に解決された typo 生成条件。
struct TypoGenerationConfig {
    table: Arc<InputTable>,
    key_topology: &'static KeyTopology,
    observed_source: ObservedSource,
}

impl TypoGenerationConfig {
    fn uses_input_character_lm_filter(&self) -> bool {
        self.observed_source == ObservedSource::ConvertTarget
    }
}

/// 探索で扱う観測単位（元のInputPieceと正規化済み文字）。
struct ObservedElement {
    input_piece: InputPiece,
    character: Character,
    neighbor_distances: HashMap<Character, f32>,
    target_characters: Vec<Character>,
}

/// ヒープ管理用の軽量ラッパー。
struct ScoredHypothesis {
    hypothesis: ZenzaiTypoHypothesis,
    score: f32,
}

impl ScoredHypothesis {
    fn new(hypothesis: ZenzaiTypoHypothesis) -> Self {
        let score = hypothesis.score;
        Self { hypothesis, score }
    }
}

impl HeapOrd for ScoredHypothesis {
    fn lt(&self, other: &Self) -> bool {
        self.score < other.score
    }
}

/// deferred評価キューに積む未評価展開。
struct DeferredRequest {
    /// `expandWithDeferred` に渡されたbeam内の親仮説位置。
    parent_index: usize,
    advance: Advance,
    upper_bound_score: f32,
}

/// 1 回の前進（`correctedAppend` から `lastInputPiece` まで）
#[derive(Clone)]
struct Advance {
    corrected_append: String,
    observed_count: usize,
    channel_add: f32,
    emitted: String,
    pending: String,
    last_input_piece: InputPiece,
}

struct TokenLogProb {
    token: i64,
    log_prob: f32,
}

impl HeapOrd for TokenLogProb {
    fn lt(&self, other: &Self) -> bool {
        self.log_prob < other.log_prob
    }
}

/// 次トークン分布と文字列->token変換をキャッシュするLMスコアラー。
struct LMScorer<'a, C: ZenzCompatibleInputLanguageModelContext> {
    context: &'a mut C,
    cache: &'a mut ZenzaiTypoGenerationCache,
    metrics: Option<ZenzaiTypoGenerationMetrics>,
}

impl<'a, C: ZenzCompatibleInputLanguageModelContext> LMScorer<'a, C> {
    fn new(
        context: &'a mut C,
        left_side_context: &str,
        input_style: &InputStyle,
        cache: &'a mut ZenzaiTypoGenerationCache,
        metrics: Option<ZenzaiTypoGenerationMetrics>,
    ) -> Self {
        let mut scorer = Self {
            context,
            cache,
            metrics,
        };
        scorer.prepare_finite_history_cache();
        scorer.prepare_input_style(input_style);
        scorer.prepare_prompt(left_side_context);
        scorer
    }

    fn prepare_finite_history_cache(&mut self) {
        let namespace = self
            .context
            .finite_history_cache_descriptor()
            .map(|descriptor| descriptor.namespace);
        if self.cache.finite_history_cache_namespace == namespace {
            return;
        }
        self.cache.invalidate_for_model_change();
        self.cache.finite_history_cache_namespace = namespace;
    }

    fn prepare_input_style(&mut self, input_style: &InputStyle) {
        if self.cache.cached_input_style.as_ref() == Some(input_style) {
            return;
        }
        self.cache.cached_input_style = Some(input_style.clone());
        self.cache.input_transition_cache = HashMap::new();
        self.cache.pending_first_token_ids_cache = HashMap::new();
        self.cache.incremental_checkpoint = None;
    }

    fn prepare_prompt(&mut self, left_side_context: &str) {
        let vocab_size = self.context.vocab_size();
        if self.cache.vocab_size != 0 && self.cache.vocab_size != vocab_size {
            self.cache.invalidate_all();
        }
        self.cache.vocab_size = vocab_size;
        let prompt = ZenzPromptBuilder::typo_correction_prompt_prefix(left_side_context);
        if self.cache.prompt != prompt || self.cache.prompt_token_ids.is_empty() {
            self.cache.prompt_token_ids = self.context.encode_raw(&prompt);
            self.cache.prompt = prompt;
            self.cache.lm_root_state = ZenzaiTypoLMState::new(Vec::new());
            self.cache.lm_cached_distribution_count = 0;
            self.cache.incremental_checkpoint = None;
        }
    }

    fn encode_raw(&mut self, text: &str) -> Vec<i64> {
        if let Some(cached) = self.cache.encode_cache.get(text) {
            return cached.clone();
        }
        let token_ids = self.context.encode_raw(text);
        self.cache
            .encode_cache
            .insert(text.to_string(), token_ids.clone());
        token_ids
    }

    fn top_k_characters(
        &mut self,
        emitted_lm_state: &Arc<ZenzaiTypoLMState>,
        k: isize,
    ) -> Vec<Character> {
        if let Some(distribution) = emitted_lm_state.distribution()
            && let Some(cached) = lock_ignoring_poison(&distribution.derived)
                .top_characters
                .get(&k)
        {
            return cached.clone();
        }
        let Some(next_log_probs) = self.next_log_probs(emitted_lm_state) else {
            return Vec::new();
        };
        let mut heap = FixedSizeHeap::<TokenLogProb>::new(1.max(k.saturating_mul(4)));
        for (token_id, log_prob) in next_log_probs.next_log_probs.iter().enumerate() {
            heap.insert_if_possible(TokenLogProb {
                token: i64::try_from(token_id).unwrap_or(i64::MAX),
                log_prob: *log_prob,
            });
        }
        let mut chars: Vec<Character> = Vec::new();
        let mut seen: HashSet<Character> = HashSet::new();
        let ordered: Vec<i64> = stable_sorted_by(
            heap.unordered()
                .iter()
                .map(|item| (item.token, item.log_prob))
                .collect(),
            |a, b| b.1 < a.1,
        )
        .into_iter()
        .map(|item| item.0)
        .collect();
        for token in ordered {
            let Some(char) = self.token_to_single_character(token) else {
                continue;
            };
            if seen.contains(&char) {
                continue;
            }
            seen.insert(char.clone());
            chars.push(char);
            if isize::try_from(chars.len()).is_ok_and(|count| count >= k) {
                break;
            }
        }
        if let Some(distribution) = emitted_lm_state.distribution() {
            lock_ignoring_poison(&distribution.derived)
                .top_characters
                .insert(k, chars.clone());
        }
        chars
    }

    fn append_and_score(
        &mut self,
        emitted_lm_state: &Arc<ZenzaiTypoLMState>,
        lm_score: f32,
        append_text: &str,
    ) -> Option<(Arc<ZenzaiTypoLMState>, f32)> {
        let append_token_ids = self.encode_raw(append_text);
        if append_token_ids.is_empty() {
            return Some((Arc::clone(emitted_lm_state), lm_score));
        }
        let mut current_state = Arc::clone(emitted_lm_state);
        let mut current_score = lm_score;
        for token_id in append_token_ids {
            let log_probs = self.next_log_probs(&current_state)?;
            let index = usize::try_from(token_id).ok()?;
            current_score += *log_probs.next_log_probs.get(index)?;
            current_state = Self::child_state(&current_state, token_id);
        }
        Some((current_state, current_score))
    }

    fn token_to_single_character(&mut self, token: i64) -> Option<Character> {
        if let Some(cached) = self.cache.token_char_cache.get(&token) {
            return cached.clone();
        }
        let char = self.context.token_to_single_character(token);
        self.cache.token_char_cache.insert(token, char.clone());
        char
    }

    fn consume_with_emission(
        &mut self,
        pending: &str,
        new_character: &Character,
        table: &InputTable,
    ) -> (String, String) {
        let key = ZenzaiTypoInputTransitionKey {
            pending: pending.to_string(),
            new_character: new_character.clone(),
        };
        if let Some(cached) = self.cache.input_transition_cache.get(&key) {
            return (cached.emitted.clone(), cached.pending.clone());
        }
        let value = ZenzaiTypoCandidateGenerator::compute_consume_with_emission(
            pending,
            new_character,
            table,
        );
        self.cache.input_transition_cache.insert(
            key,
            ZenzaiTypoInputTransitionValue {
                emitted: value.0.clone(),
                pending: value.1.clone(),
            },
        );
        value
    }

    fn pending_first_token_ids(&mut self, pending: &str, table: &InputTable) -> Vec<i64> {
        if let Some(cached) = self.cache.pending_first_token_ids_cache.get(pending) {
            return cached.clone();
        }
        let token_ids =
            ZenzaiTypoCandidateGenerator::compute_pending_first_token_ids(pending, table, self);
        self.cache
            .pending_first_token_ids_cache
            .insert(pending.to_string(), token_ids.clone());
        token_ids
    }

    fn child_state(parent: &Arc<ZenzaiTypoLMState>, token_id: i64) -> Arc<ZenzaiTypoLMState> {
        let mut links = lock_ignoring_poison(&parent.links);
        if let Some(child) = links.children.get(&token_id) {
            return Arc::clone(child);
        }
        let mut emitted_token_ids = parent.emitted_token_ids.clone();
        emitted_token_ids.push(token_id);
        let child = ZenzaiTypoLMState::new(emitted_token_ids);
        links.children.insert(token_id, Arc::clone(&child));
        child
    }

    fn next_log_probs(
        &mut self,
        emitted_lm_state: &Arc<ZenzaiTypoLMState>,
    ) -> Option<Arc<ZenzaiTypoLMDistribution>> {
        if let Some(metrics) = &mut self.metrics {
            metrics.lm_request_count += 1;
        }
        if let Some(cached) = emitted_lm_state.distribution() {
            if let Some(metrics) = &mut self.metrics {
                metrics.lm_cache_hit_count += 1;
            }
            return Some(cached);
        }
        let finite_history_key: Option<Vec<i64>> =
            if let Some(descriptor) = self.context.finite_history_cache_descriptor() {
                let emitted = &emitted_lm_state.emitted_token_ids;
                if descriptor.token_limit == 0 {
                    Some(Vec::new())
                } else {
                    let limit = usize::try_from(descriptor.token_limit).unwrap_or(0);
                    if emitted.len() >= limit {
                        Some(
                            emitted
                                .get(emitted.len() - limit..)
                                .unwrap_or_default()
                                .to_vec(),
                        )
                    } else {
                        let all: Vec<i64> = self
                            .cache
                            .prompt_token_ids
                            .iter()
                            .chain(emitted.iter())
                            .copied()
                            .collect();
                        let start = all.len().saturating_sub(limit);
                        Some(all.get(start..).unwrap_or_default().to_vec())
                    }
                }
            } else {
                None
            };
        if let Some(finite_history_key) = &finite_history_key
            && let Some(cached) = self
                .cache
                .finite_history_distributions
                .get(finite_history_key)
        {
            let cached = Arc::clone(cached);
            if let Some(metrics) = &mut self.metrics {
                metrics.lm_cache_hit_count += 1;
            }
            lock_ignoring_poison(&emitted_lm_state.links).distribution = Some(Arc::clone(&cached));
            return Some(cached);
        }
        if let Some(metrics) = &mut self.metrics {
            metrics.lm_evaluation_count += 1;
        }
        let values = self.context.next_log_probs(
            &self.cache.prompt_token_ids,
            &emitted_lm_state.emitted_token_ids,
        )?;
        let distribution = Arc::new(ZenzaiTypoLMDistribution::new(values));
        lock_ignoring_poison(&emitted_lm_state.links).distribution =
            Some(Arc::clone(&distribution));
        if let Some(finite_history_key) = finite_history_key {
            self.cache
                .finite_history_distributions
                .insert(finite_history_key, Arc::clone(&distribution));
        }
        self.cache.lm_cached_distribution_count += 1;
        Some(distribution)
    }
}

/// `enum ZenzaiTypoCandidateGenerator`
pub struct ZenzaiTypoCandidateGenerator;

impl ZenzaiTypoCandidateGenerator {
    fn canonical_character(piece: &InputPiece) -> Option<Character> {
        let raw: Character = match piece {
            InputPiece::Character(c) => c.clone(),
            InputPiece::Key {
                intention, input, ..
            } => intention.clone().unwrap_or_else(|| input.clone()),
            InputPiece::CompositionSeparator => return None,
        };
        let lowered = swift_lowercased(raw.as_str());
        Some(characters(&lowered).into_iter().next().unwrap_or(raw))
    }

    fn neighbor_distance(
        piece: &InputPiece,
        topology: &KeyTopology,
        observed: &Character,
    ) -> Option<f32> {
        let canonical = Self::canonical_character(piece)?;
        topology
            .neighbor_distances(&canonical)?
            .get(observed)
            .copied()
    }

    /// `resolveNGramContext(experimentalConfig:cache:)`
    #[must_use]
    pub fn resolve_ngram_context(
        experimental_config: &ExperimentalTypoCorrectionConfig,
        cache: &mut NGramCache,
    ) -> Option<NGramContext> {
        let TypoCorrectionLanguageModel::Ngram(ngram_config) = &experimental_config.language_model
        else {
            return None;
        };

        let raw_prefix = ngram_config.prefix.trim().to_string();
        if raw_prefix.is_empty() {
            return None;
        }
        let n = 1.max(ngram_config.n);
        let d = ngram_config.d;

        let trimmed_underscore_prefix = raw_prefix.trim_end_matches('_').to_string();
        let mut candidate_prefixes: Vec<String> = Vec::new();
        for prefix in [raw_prefix.clone(), trimmed_underscore_prefix] {
            if !prefix.is_empty() && !candidate_prefixes.contains(&prefix) {
                candidate_prefixes.push(prefix);
            }
        }
        let required_suffixes = [
            "_c_abc.marisa",
            "_u_abx.marisa",
            "_u_xbc.marisa",
            "_r_xbx.marisa",
        ];

        let resolved_prefix = candidate_prefixes
            .iter()
            .find(|prefix| {
                required_suffixes
                    .iter()
                    .all(|suffix| Path::new(&format!("{prefix}{suffix}")).exists())
            })
            .cloned();

        let Some(resolved_prefix) = resolved_prefix else {
            if !cache.load_attempted {
                swift_utils::debug!(
                    "[Warning] ExperimentalTypoCorrectionConfig.languageModel=.ngram is set, but required n-gram files were not found."
                );
                swift_utils::debug!("[Warning] Checked prefixes:", candidate_prefixes.join(", "));
                cache.load_attempted = true;
            }
            return None;
        };

        let model = if let Some(existing) = cache.model
            && cache.resolved_prefix.as_deref() == Some(resolved_prefix.as_str())
            && cache.n == n
            && cache.d == d
        {
            existing
        } else {
            let tokenizer = ZenzTokenizer::new(true).ok()?;
            let model = EfficientNGram::new(
                &resolved_prefix,
                i64::try_from(n).unwrap_or(i64::MAX),
                d,
                &tokenizer,
            );
            cache.model = Some(model);
            cache.resolved_prefix = Some(resolved_prefix.clone());
            cache.n = n;
            cache.d = d;
            cache.load_attempted = true;
            model
        };
        Some(NGramContext::new(
            model,
            format!("{resolved_prefix}|n={n}|d={}", d.to_bits()),
            0.max(n - 1),
            ZenzTokenizer::new(true).ok()?,
        ))
    }

    /// `generate(context:leftSideContext:composingText:inputStyle:experimentalConfig:cache:)`
    #[must_use]
    pub fn generate<C: ZenzCompatibleInputLanguageModelContext>(
        context: &mut C,
        left_side_context: &str,
        composing_text: &ComposingText,
        input_style: &InputStyle,
        experimental_config: &ExperimentalTypoCorrectionConfig,
        cache: &mut ZenzaiTypoGenerationCache,
    ) -> Vec<ZenzaiTypoCandidate> {
        let metrics = experimental_config
            .collects_performance_metrics
            .then(ZenzaiTypoGenerationMetrics::default);
        cache.last_metrics = ZenzaiTypoGenerationMetrics::default();
        let mode = Self::resolve_generation_config(input_style);
        let observed_elements =
            Self::observed_elements(composing_text, mode.observed_source, mode.key_topology);
        if observed_elements.is_empty() {
            return Vec::new();
        }
        let mut scorer = LMScorer::new(context, left_side_context, input_style, cache, metrics);
        if let Some(metrics) = &mut scorer.metrics {
            metrics.input_element_count = observed_elements.len();
        }
        let result = Self::run(
            &mut scorer,
            input_style,
            experimental_config,
            &mode,
            &observed_elements,
        );
        // `defer`: 診断値を保存する
        if let Some(mut metrics) = scorer.metrics.take() {
            metrics.lm_cache_entry_count = if scorer.cache.finite_history_cache_namespace.is_none()
            {
                scorer.cache.lm_cached_distribution_count
            } else {
                scorer.cache.finite_history_distributions.len()
            };
            scorer.cache.last_metrics = metrics;
        }
        result
    }

    fn initial_hypothesis<C: ZenzCompatibleInputLanguageModelContext>(
        scorer: &LMScorer<'_, C>,
    ) -> ZenzaiTypoHypothesis {
        ZenzaiTypoHypothesis {
            corrected_input: String::new(),
            emitted_text: String::new(),
            emitted_lm_state: Arc::clone(&scorer.cache.lm_root_state),
            j: 0,
            prev_emitted_char: None,
            score: 0.0,
            lm_score: 0.0,
            channel_cost: 0.0,
            generator_state: Some(ZenzaiTypoGeneratorState {
                pending: String::new(),
                prev_input_piece: None,
                proxy_logp: 0.0,
            }),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "元の generate の本体をそのまま移した"
    )]
    fn run<C: ZenzCompatibleInputLanguageModelContext>(
        scorer: &mut LMScorer<'_, C>,
        input_style: &InputStyle,
        experimental_config: &ExperimentalTypoCorrectionConfig,
        mode: &TypoGenerationConfig,
        observed_elements: &[ObservedElement],
    ) -> Vec<ZenzaiTypoCandidate> {
        let max_steps = experimental_config.max_steps.unwrap_or_else(|| {
            isize::try_from(observed_elements.len() * 2 + 8).unwrap_or(isize::MAX)
        });

        let observed_input_pieces: Vec<InputPiece> = observed_elements
            .iter()
            .map(|element| element.input_piece.clone())
            .collect();
        let observed_characters: Vec<Character> = observed_elements
            .iter()
            .map(|element| element.character.clone())
            .collect();
        let previous_input_pieces: Vec<InputPiece> = observed_input_pieces
            .get(..observed_input_pieces.len().saturating_sub(1))
            .unwrap_or_default()
            .to_vec();
        let previous_characters: Vec<Character> = observed_characters
            .get(..observed_characters.len().saturating_sub(1))
            .unwrap_or_default()
            .to_vec();
        let resume_checkpoint: Option<ZenzaiTypoIncrementalCheckpoint> = scorer
            .cache
            .incremental_checkpoint
            .as_ref()
            .filter(|checkpoint| {
                experimental_config.uses_incremental_checkpoint
                    && checkpoint.prompt == scorer.cache.prompt
                    && &checkpoint.input_style == input_style
                    && &checkpoint.config == experimental_config
                    && checkpoint.observed_input_pieces == previous_input_pieces
                    && checkpoint.observed_characters == previous_characters
            })
            .cloned();
        let mut beam: Vec<ZenzaiTypoHypothesis> = match &resume_checkpoint {
            Some(checkpoint) => checkpoint.beam.clone(),
            None => vec![Self::initial_hypothesis(scorer)],
        };
        let mut completed_step_count: isize = resume_checkpoint.as_ref().map_or(0, |checkpoint| {
            isize::try_from(checkpoint.completed_step_count).unwrap_or(isize::MAX)
        });
        let mut next_checkpoint: Option<ZenzaiTypoIncrementalCheckpoint> = None;
        if let Some(metrics) = &mut scorer.metrics {
            metrics.peak_beam_size = beam.len();
        }

        while completed_step_count < max_steps {
            // 1文字追加後も探索が同一である範囲だけを保存する。observedCountは最大2なので、
            // current tailの2文字前へ到達する前ならisInputTail/reachesTailの分岐に触れない。
            if experimental_config.uses_incremental_checkpoint
                && observed_elements.len() >= 3
                && beam
                    .iter()
                    .all(|hypothesis| hypothesis.j <= observed_elements.len() - 3)
            {
                next_checkpoint = Some(ZenzaiTypoIncrementalCheckpoint {
                    prompt: scorer.cache.prompt.clone(),
                    input_style: input_style.clone(),
                    config: experimental_config.clone(),
                    observed_input_pieces: observed_input_pieces.clone(),
                    observed_characters: observed_characters.clone(),
                    beam: beam.clone(),
                    completed_step_count: usize::try_from(completed_step_count).unwrap_or(0),
                });
            }
            if let Some(metrics) = &mut scorer.metrics {
                metrics.step_count += 1;
            }
            let (expanded, all_consumed) = Self::expand_with_deferred(
                &beam,
                observed_elements,
                &mode.table,
                mode.key_topology,
                mode.uses_input_character_lm_filter(),
                scorer,
                experimental_config,
            );
            if expanded.is_empty() {
                break;
            }
            let mut sorted = stable_sorted_by(expanded, |a, b| a.score > b.score);
            sorted.truncate(usize::try_from(experimental_config.beam_size).unwrap_or(usize::MAX));
            beam = sorted;
            completed_step_count += 1;
            if let Some(metrics) = &mut scorer.metrics {
                metrics.peak_beam_size = metrics.peak_beam_size.max(beam.len());
            }
            if all_consumed {
                break;
            }
        }
        scorer.cache.incremental_checkpoint = next_checkpoint;

        let consumed: Vec<ZenzaiTypoHypothesis> = beam
            .iter()
            .filter(|hypothesis| hypothesis.j == observed_elements.len())
            .cloned()
            .collect();
        let finals: Vec<ZenzaiTypoHypothesis> = if consumed.is_empty() {
            beam.iter()
                .filter_map(|hypothesis| {
                    Self::complete_hypothesis(hypothesis, observed_elements, &mode.table, scorer)
                })
                .collect()
        } else {
            consumed
        };

        let mut merged_finals = finals;
        // original入力をbeam探索と独立に明示採点し、比較基準を常に候補集合へ含める。
        let initial = Self::initial_hypothesis(scorer);
        if let Some(explicit_original) =
            Self::complete_hypothesis(&initial, observed_elements, &mode.table, scorer)
        {
            merged_finals.push(explicit_original);
        }

        if merged_finals.is_empty() {
            return Vec::new();
        }
        let sorted = stable_sorted_by(merged_finals, |a, b| a.score > b.score);
        // INFALLIBLE: 空でないことを確かめた直後。
        let best_score = at_ref(&sorted, 0).score;

        let mut unique: IndexMap<String, ZenzaiTypoCandidate> = IndexMap::new();
        for hypothesis in &sorted {
            let converted_text = format!(
                "{}{}",
                hypothesis.emitted_text,
                hypothesis
                    .generator_state
                    .as_ref()
                    .map_or("", |state| state.pending.as_str())
            );
            let candidate = ZenzaiTypoCandidate {
                corrected_input: hypothesis.corrected_input.clone(),
                converted_text,
                score: hypothesis.score,
                lm_score: hypothesis.lm_score,
                channel_cost: hypothesis.channel_cost,
                prominence: (hypothesis.score - best_score).exp(),
            };
            if let Some(existing) = unique.get(&candidate.corrected_input)
                && existing.score >= candidate.score
            {
                continue;
            }
            unique.insert(candidate.corrected_input.clone(), candidate);
            if isize::try_from(unique.len())
                .is_ok_and(|count| count >= experimental_config.n_best.saturating_mul(3))
            {
                break;
            }
        }

        let mut result = stable_sorted_by(unique.into_values().collect(), |a, b| a.score > b.score);
        result.truncate(usize::try_from(experimental_config.n_best).unwrap_or(usize::MAX));
        result
    }

    /// `table.possibleNexts.isEmpty` の否定（鍵がすべて文字で、2 文字以上のものがあるか）
    fn table_has_possible_nexts(table: &InputTable) -> bool {
        table.base_mapping().entries().iter().any(|(key, _)| {
            let chars: Vec<Character> = key
                .iter()
                .filter_map(|element| match element {
                    KeyElement::Piece(InputPiece::Character(c)) => Some(c.clone()),
                    _ => None,
                })
                .collect();
            chars.len() == key.len() && characters(&join(&chars)).len() > 1
        })
    }

    fn resolve_generation_config(input_style: &InputStyle) -> TypoGenerationConfig {
        match input_style {
            InputStyle::Roman2Kana => TypoGenerationConfig {
                table: InputStyleManager::shared().table(&InputTableID::DefaultRomanToKana),
                key_topology: KeyTopology::mac_os_standard_qwerty(),
                observed_source: ObservedSource::ComposingInput,
            },
            InputStyle::Mapped(id) => {
                let table = InputStyleManager::shared().table(id);
                if Self::table_has_possible_nexts(&table) {
                    TypoGenerationConfig {
                        table,
                        key_topology: KeyTopology::ios_standard_qwerty(),
                        observed_source: ObservedSource::ComposingInput,
                    }
                } else {
                    TypoGenerationConfig {
                        table: InputTable::empty(),
                        key_topology: KeyTopology::ios_standard_flick_tenkey(),
                        observed_source: ObservedSource::ConvertTarget,
                    }
                }
            }
            InputStyle::Direct => TypoGenerationConfig {
                table: InputTable::empty(),
                key_topology: KeyTopology::ios_standard_flick_tenkey(),
                observed_source: ObservedSource::ConvertTarget,
            },
        }
    }

    fn observed_elements(
        composing_text: &ComposingText,
        source: ObservedSource,
        key_topology: &KeyTopology,
    ) -> Vec<ObservedElement> {
        let make_element = |input_piece: InputPiece, character: Character| -> ObservedElement {
            let neighbor_distances = key_topology
                .neighbor_distances(&character)
                .cloned()
                .unwrap_or_default();
            let mut target_characters: Vec<Character> = vec![character.clone()];
            target_characters.extend(neighbor_distances.keys().cloned());
            let target_characters = stable_sorted_by(target_characters, character_less);
            ObservedElement {
                input_piece,
                character,
                neighbor_distances,
                target_characters,
            }
        };
        if source == ObservedSource::ConvertTarget {
            return characters(&composing_text.convert_target().to_katakana())
                .into_iter()
                .map(|character| make_element(InputPiece::Character(character.clone()), character))
                .collect();
        }
        let mut result: Vec<ObservedElement> = Vec::with_capacity(composing_text.input().len());
        for element in composing_text.input() {
            let Some(normalized) = Self::canonical_character(&element.piece) else {
                continue;
            };
            result.push(make_element(element.piece.clone(), normalized));
        }
        result
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Swift の関数と同じ引数を同じ順で受ける"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "元の関数をそのまま移した（入れ子関数は別の関数に出した）"
    )]
    fn expand_candidates<C: ZenzCompatibleInputLanguageModelContext>(
        hypothesis: &ZenzaiTypoHypothesis,
        parent_index: usize,
        observed_elements: &[ObservedElement],
        table: &InputTable,
        key_topology: &KeyTopology,
        use_input_character_lm_filter: bool,
        scorer: &mut LMScorer<'_, C>,
        config: &ExperimentalTypoCorrectionConfig,
    ) -> (Vec<ZenzaiTypoHypothesis>, Vec<DeferredRequest>) {
        let (Some(observed_element), Some(base_state)) = (
            observed_elements.get(hypothesis.j),
            hypothesis.generator_state.as_ref(),
        ) else {
            return (vec![hypothesis.clone()], Vec::new());
        };
        let observed = &observed_element.character;
        let is_input_tail = hypothesis.j == observed_elements.len() - 1;
        let neighbor_distances = &observed_element.neighbor_distances;
        let target_chars: Vec<Character> = if use_input_character_lm_filter {
            let lm_top_chars: HashSet<Character> = scorer
                .top_k_characters(&hypothesis.emitted_lm_state, config.top_k)
                .into_iter()
                .collect();
            let scored_targets: Vec<Character> = observed_element
                .target_characters
                .iter()
                .filter(|c| *c == observed || lm_top_chars.contains(*c))
                .cloned()
                .collect();
            if scored_targets.is_empty() {
                vec![observed.clone()]
            } else {
                stable_sorted_by(scored_targets, character_less)
            }
        } else {
            observed_element.target_characters.clone()
        };
        let mut immediate: Vec<ZenzaiTypoHypothesis> = Vec::with_capacity(20);
        let mut deferred: Vec<DeferredRequest> = Vec::with_capacity(8);

        let add_advance = |scorer: &mut LMScorer<'_, C>,
                           true_seq: &[Character],
                           observed_count: usize,
                           channel_add: f32,
                           last_input_piece: InputPiece,
                           immediate: &mut Vec<ZenzaiTypoHypothesis>,
                           deferred: &mut Vec<DeferredRequest>| {
            let Some(last) = true_seq.last() else {
                return;
            };
            let corrected_append = join(true_seq);
            let mut pending = base_state.pending.clone();
            let mut emitted = String::new();
            for char in true_seq {
                let consumed = scorer.consume_with_emission(&pending, char, table);
                emitted += &consumed.0;
                pending = consumed.1;
            }
            let reaches_tail = hypothesis.j + observed_count - 1 == observed_elements.len() - 1;
            if reaches_tail && !pending.is_empty() {
                // INFALLIBLE: 添字は `reachesTail` の判定どおり末尾の観測要素。
                let observed_last =
                    &at_ref(observed_elements, hypothesis.j + observed_count - 1).character;
                if last != observed_last || channel_add > 0.0 {
                    return;
                }
            }
            Self::evaluate_or_defer(
                hypothesis,
                parent_index,
                base_state,
                Advance {
                    corrected_append,
                    observed_count,
                    channel_add,
                    emitted,
                    pending,
                    last_input_piece,
                },
                table,
                scorer,
                immediate,
                deferred,
            );
        };

        for target in &target_chars {
            let is_identity = target == observed;
            let substitution_distance = neighbor_distances.get(target).copied().unwrap_or(1.0);
            add_advance(
                scorer,
                std::slice::from_ref(target),
                1,
                if is_identity {
                    0.0
                } else {
                    config.alpha * substitution_distance
                },
                if is_identity {
                    observed_element.input_piece.clone()
                } else {
                    InputPiece::Character(target.clone())
                },
                &mut immediate,
                &mut deferred,
            );
        }

        if !is_input_tail
            && let Some(prev_input) = &base_state.prev_input_piece
            && let Some(insertion_distance) =
                Self::neighbor_distance(prev_input, key_topology, observed)
        {
            let new_proxy_logp = Self::pending_proxy_log_prob(
                &base_state.pending,
                &hypothesis.emitted_lm_state,
                table,
                scorer,
            );
            if new_proxy_logp.is_finite() {
                let mut inserted = hypothesis.clone();
                inserted.j += 1;
                inserted.channel_cost += config.beta * insertion_distance;
                inserted.lm_score = hypothesis.lm_score - base_state.proxy_logp + new_proxy_logp;
                inserted.score = inserted.lm_score - inserted.channel_cost;
                let mut inserted_state = base_state.clone();
                inserted_state.proxy_logp = new_proxy_logp;
                inserted.generator_state = Some(inserted_state);
                immediate.push(inserted);
            }
        }

        if let Some(next_element) = observed_elements.get(hypothesis.j + 1) {
            let observed2 = &next_element.character;
            if observed != observed2 {
                add_advance(
                    scorer,
                    &[observed2.clone(), observed.clone()],
                    2,
                    config.gamma,
                    observed_element.input_piece.clone(),
                    &mut immediate,
                    &mut deferred,
                );
            }
        }

        (immediate, deferred)
    }

    /// `evaluateOrDefer`（`appendImmediate` を含む）
    #[expect(
        clippy::too_many_arguments,
        reason = "Swift の入れ子関数が捕まえていた変数を引数にした"
    )]
    fn evaluate_or_defer<C: ZenzCompatibleInputLanguageModelContext>(
        hypothesis: &ZenzaiTypoHypothesis,
        parent_index: usize,
        base_state: &ZenzaiTypoGeneratorState,
        advance: Advance,
        table: &InputTable,
        scorer: &mut LMScorer<'_, C>,
        immediate: &mut Vec<ZenzaiTypoHypothesis>,
        deferred: &mut Vec<DeferredRequest>,
    ) {
        let append_immediate =
            |scorer: &mut LMScorer<'_, C>,
             advance: &Advance,
             immediate: &mut Vec<ZenzaiTypoHypothesis>| {
                if let Some(evaluated) =
                    Self::evaluate_advance(hypothesis, base_state, advance, table, scorer)
                {
                    immediate.push(evaluated);
                }
            };
        if advance.emitted.is_empty() {
            append_immediate(scorer, &advance, immediate);
            return;
        }
        let old_proxy_logp = base_state.proxy_logp;
        if !old_proxy_logp.is_finite() {
            return;
        }
        let base_lm_score = hypothesis.lm_score - old_proxy_logp;
        let Some(first_char) = characters(&advance.emitted).into_iter().next() else {
            append_immediate(scorer, &advance, immediate);
            return;
        };
        let first_tokens = scorer.encode_raw(first_char.as_str());
        let (true, Some(first_token)) = (first_tokens.len() == 1, first_tokens.first().copied())
        else {
            append_immediate(scorer, &advance, immediate);
            return;
        };
        let Some(next_log_probs) = scorer.next_log_probs(&hypothesis.emitted_lm_state) else {
            append_immediate(scorer, &advance, immediate);
            return;
        };
        let Some(first_log_prob) = usize::try_from(first_token)
            .ok()
            .and_then(|index| next_log_probs.next_log_probs.get(index))
        else {
            return;
        };
        let upper_bound_lm = base_lm_score + *first_log_prob;
        let upper_bound_score = upper_bound_lm - (hypothesis.channel_cost + advance.channel_add);
        deferred.push(DeferredRequest {
            parent_index,
            advance,
            upper_bound_score,
        });
    }

    fn expand_with_deferred<C: ZenzCompatibleInputLanguageModelContext>(
        beam: &[ZenzaiTypoHypothesis],
        observed_elements: &[ObservedElement],
        table: &InputTable,
        key_topology: &KeyTopology,
        use_input_character_lm_filter: bool,
        scorer: &mut LMScorer<'_, C>,
        config: &ExperimentalTypoCorrectionConfig,
    ) -> (Vec<ZenzaiTypoHypothesis>, bool) {
        let mut heap = FixedSizeHeap::<ScoredHypothesis>::new(1.max(config.beam_size));
        let mut deferred_requests: Vec<DeferredRequest> = Vec::new();
        let mut all_consumed = true;
        let mut viable_hypothesis_count: usize = 0;

        for (parent_index, hypothesis) in beam.iter().enumerate() {
            if hypothesis.j >= observed_elements.len() {
                viable_hypothesis_count += 1;
                heap.insert_if_possible(ScoredHypothesis::new(hypothesis.clone()));
                continue;
            }
            all_consumed = false;
            let (immediate, deferred) = Self::expand_candidates(
                hypothesis,
                parent_index,
                observed_elements,
                table,
                key_topology,
                use_input_character_lm_filter,
                scorer,
                config,
            );
            if let Some(metrics) = &mut scorer.metrics {
                metrics.expanded_hypothesis_count += immediate.len() + deferred.len();
            }
            for candidate in immediate {
                viable_hypothesis_count += 1;
                heap.insert_if_possible(ScoredHypothesis::new(candidate));
            }
            deferred_requests.extend(deferred);
        }

        if !deferred_requests.is_empty() {
            let deferred_requests = stable_sorted_by(deferred_requests, |a, b| {
                a.upper_bound_score > b.upper_bound_score
            });
            let total = deferred_requests.len();
            for (index, request) in deferred_requests.iter().enumerate() {
                if isize::try_from(heap.unordered().len())
                    .is_ok_and(|count| count >= 1.max(config.beam_size))
                    && let Some(cutoff) = heap.min().map(|item| item.score)
                    && request.upper_bound_score < cutoff
                {
                    if let Some(metrics) = &mut scorer.metrics {
                        metrics.upper_bound_pruned_hypothesis_count += total - index;
                    }
                    break;
                }
                // INFALLIBLE: `parentIndex` は `beam` の添字。
                let parent = at_ref(beam, request.parent_index);
                let Some(base_state) = parent.generator_state.as_ref() else {
                    continue;
                };
                let Some(evaluated) =
                    Self::evaluate_advance(parent, base_state, &request.advance, table, scorer)
                else {
                    continue;
                };
                viable_hypothesis_count += 1;
                heap.insert_if_possible(ScoredHypothesis::new(evaluated));
            }
        }

        let expanded: Vec<ZenzaiTypoHypothesis> = stable_sorted_by(
            heap.unordered()
                .iter()
                .map(|item| (item.score, item.hypothesis.clone()))
                .collect(),
            |a, b| a.0 > b.0,
        )
        .into_iter()
        .map(|item| item.1)
        .collect();
        if let Some(metrics) = &mut scorer.metrics {
            metrics.beam_pruned_hypothesis_count +=
                viable_hypothesis_count.saturating_sub(expanded.len());
        }
        (expanded, all_consumed)
    }

    fn evaluate_advance<C: ZenzCompatibleInputLanguageModelContext>(
        parent: &ZenzaiTypoHypothesis,
        base_state: &ZenzaiTypoGeneratorState,
        advance: &Advance,
        table: &InputTable,
        scorer: &mut LMScorer<'_, C>,
    ) -> Option<ZenzaiTypoHypothesis> {
        let old_proxy_logp = base_state.proxy_logp;
        if !old_proxy_logp.is_finite() {
            return None;
        }
        let base_lm_score = parent.lm_score - old_proxy_logp;
        let mut emitted_lm_state = Arc::clone(&parent.emitted_lm_state);
        let mut emitted_logp: f32 = 0.0;
        let mut prev_emitted_char = parent.prev_emitted_char.clone();
        if !advance.emitted.is_empty() {
            let (state, score) =
                scorer.append_and_score(&emitted_lm_state, 0.0, &advance.emitted)?;
            emitted_lm_state = state;
            emitted_logp = score;
            prev_emitted_char = characters(&advance.emitted).into_iter().next_back();
        }
        let new_proxy_logp =
            Self::pending_proxy_log_prob(&advance.pending, &emitted_lm_state, table, scorer);
        if !new_proxy_logp.is_finite() {
            return None;
        }

        let mut next_state = base_state.clone();
        next_state.pending.clone_from(&advance.pending);
        next_state.prev_input_piece = Some(advance.last_input_piece.clone());
        next_state.proxy_logp = new_proxy_logp;

        let mut next = parent.clone();
        next.corrected_input += &advance.corrected_append;
        next.emitted_text += &advance.emitted;
        next.emitted_lm_state = emitted_lm_state;
        next.lm_score = base_lm_score + emitted_logp + new_proxy_logp;
        next.channel_cost += advance.channel_add;
        next.score = next.lm_score - next.channel_cost;
        next.j += advance.observed_count;
        next.prev_emitted_char = prev_emitted_char;
        next.generator_state = Some(next_state);
        Some(next)
    }

    fn complete_hypothesis<C: ZenzCompatibleInputLanguageModelContext>(
        hypothesis: &ZenzaiTypoHypothesis,
        observed_elements: &[ObservedElement],
        table: &InputTable,
        scorer: &mut LMScorer<'_, C>,
    ) -> Option<ZenzaiTypoHypothesis> {
        if hypothesis.j >= observed_elements.len() {
            return Some(hypothesis.clone());
        }
        let mut state = hypothesis.generator_state.clone()?;
        let old_proxy_logp = state.proxy_logp;
        if !old_proxy_logp.is_finite() {
            return None;
        }

        let mut completed = hypothesis.clone();
        let base_lm_score = completed.lm_score - old_proxy_logp;
        let mut newly_emitted = String::new();
        while completed.j < observed_elements.len() {
            // INFALLIBLE: ループ条件で範囲内。
            let element = at_ref(observed_elements, completed.j);
            let observed = &element.character;
            let consumed = scorer.consume_with_emission(&state.pending, observed, table);
            state.pending = consumed.1;
            state.prev_input_piece = Some(element.input_piece.clone());
            completed.corrected_input += observed.as_str();
            completed.j += 1;
            newly_emitted += &consumed.0;
        }

        let mut emitted_lm_state = Arc::clone(&completed.emitted_lm_state);
        let mut emitted_logp: f32 = 0.0;
        if !newly_emitted.is_empty() {
            let (new_state, score) =
                scorer.append_and_score(&emitted_lm_state, 0.0, &newly_emitted)?;
            emitted_lm_state = new_state;
            emitted_logp = score;
            completed.prev_emitted_char = characters(&newly_emitted).into_iter().next_back();
            completed.emitted_text += &newly_emitted;
        }
        let new_proxy_logp =
            Self::pending_proxy_log_prob(&state.pending, &emitted_lm_state, table, scorer);
        if !new_proxy_logp.is_finite() {
            return None;
        }
        state.proxy_logp = new_proxy_logp;
        completed.generator_state = Some(state);
        completed.emitted_lm_state = emitted_lm_state;
        completed.lm_score = base_lm_score + emitted_logp + new_proxy_logp;
        completed.score = completed.lm_score - completed.channel_cost;
        Some(completed)
    }

    fn compute_consume_with_emission(
        pending: &str,
        new_character: &Character,
        table: &InputTable,
    ) -> (String, String) {
        let raw = format!("{pending}{}", new_character.as_str());
        let converted = Self::apply_input_table(&raw, table);
        let next_pending = Self::pending_suffix(&raw, &converted, table);
        if next_pending.is_empty() {
            return (converted, String::new());
        }
        let converted_chars = characters(&converted);
        let pending_count = characters(&next_pending).len();
        if converted_chars.len() < pending_count {
            return (String::new(), next_pending);
        }
        (
            join(
                converted_chars
                    .get(..converted_chars.len() - pending_count)
                    .unwrap_or_default(),
            ),
            next_pending,
        )
    }

    fn apply_input_table(raw: &str, table: &InputTable) -> String {
        if raw.is_empty() {
            return String::new();
        }
        let mut buffer: Vec<Character> = Vec::new();
        for char in characters(raw) {
            table.apply(&mut buffer, &InputPiece::Character(char));
        }
        join(&buffer).to_katakana()
    }

    fn pending_suffix(raw: &str, converted: &str, table: &InputTable) -> String {
        if raw.is_empty() {
            return String::new();
        }
        let raw_chars = characters(raw);
        for length in (1..=raw_chars.len()).rev() {
            let suffix = join(
                raw_chars
                    .get(raw_chars.len() - length..)
                    .unwrap_or_default(),
            );
            if !Self::has_continuation(&suffix, table) {
                continue;
            }
            let suffix_display = Self::apply_input_table(&suffix, table);
            if !(same_string(&suffix_display, &suffix)
                && has_suffix(&characters(converted), &characters(&suffix_display)))
            {
                continue;
            }
            return suffix;
        }
        String::new()
    }

    fn has_continuation(pending: &str, table: &InputTable) -> bool {
        if table
            .possible_nexts(pending)
            .is_some_and(|nexts| !nexts.is_empty())
        {
            return true;
        }
        let pending_chars = characters(pending);
        if pending_chars.is_empty() {
            return false;
        }
        for (key, _) in table.base_mapping().entries() {
            if key.len() <= pending_chars.len() {
                continue;
            }
            let matched = pending_chars.iter().enumerate().all(|(index, char)| {
                matches!(
                    key.get(index),
                    Some(KeyElement::Piece(InputPiece::Character(c))) if c == char
                )
            });
            if matched {
                return true;
            }
        }
        false
    }

    fn possible_next_displays(pending: &str, table: &InputTable) -> Vec<String> {
        let mut result: Vec<String> = Vec::new();
        let insert = |text: String, result: &mut Vec<String>| {
            if !result.iter().any(|existing| same_string(existing, &text)) {
                result.push(text);
            }
        };
        for next in table.possible_nexts(pending).unwrap_or_default() {
            insert(next.to_katakana(), &mut result);
        }
        let pending_chars = characters(pending);
        if pending_chars.is_empty() {
            return stable_sorted_by(result, |a, b| string_less(a, b));
        }

        for (key, value) in table.base_mapping().entries() {
            let Some(any1_index) = key
                .iter()
                .position(|element| matches!(element, KeyElement::Any1))
            else {
                continue;
            };
            if any1_index != key.len() - 1 {
                continue;
            }
            let key_prefix: Vec<Character> = key
                .get(..any1_index)
                .unwrap_or_default()
                .iter()
                .filter_map(|element| match element {
                    KeyElement::Piece(InputPiece::Character(c)) => Some(c.clone()),
                    _ => None,
                })
                .collect();
            if !(key_prefix.len() == any1_index && key_prefix == pending_chars) {
                continue;
            }
            let output_prefix: Vec<Character> = value
                .iter()
                .take_while(|element| !matches!(element, ValueElement::Any1))
                .filter_map(|element| match element {
                    ValueElement::Character(c) => Some(c.clone()),
                    ValueElement::Any1 => None,
                })
                .collect();
            if !output_prefix.is_empty() {
                insert(join(&output_prefix).to_katakana(), &mut result);
            }
        }
        stable_sorted_by(result, |a, b| string_less(a, b))
    }

    fn pending_proxy_log_prob<C: ZenzCompatibleInputLanguageModelContext>(
        pending: &str,
        emitted_lm_state: &Arc<ZenzaiTypoLMState>,
        table: &InputTable,
        scorer: &mut LMScorer<'_, C>,
    ) -> f32 {
        if pending.is_empty() {
            return 0.0;
        }
        if let Some(distribution) = emitted_lm_state.distribution()
            && let Some(cached) = lock_ignoring_poison(&distribution.derived)
                .pending_proxy_log_probs
                .get(pending)
        {
            return *cached;
        }
        let first_token_ids = scorer.pending_first_token_ids(pending, table);
        if first_token_ids.is_empty() {
            return f32::NEG_INFINITY;
        }
        let Some(next_log_probs) = scorer.next_log_probs(emitted_lm_state) else {
            return f32::NEG_INFINITY;
        };
        let log_probs = &next_log_probs.next_log_probs;
        let lookup = |token_id: i64| -> Option<f32> {
            usize::try_from(token_id)
                .ok()
                .and_then(|index| log_probs.get(index))
                .copied()
        };
        let mut max_log_prob: f32 = f32::NEG_INFINITY;
        for token_id in &first_token_ids {
            let Some(value) = lookup(*token_id) else {
                continue;
            };
            if value > max_log_prob {
                max_log_prob = value;
            }
        }
        if !max_log_prob.is_finite() {
            return f32::NEG_INFINITY;
        }
        let mut sum_exp: f32 = 0.0;
        for token_id in &first_token_ids {
            let Some(value) = lookup(*token_id) else {
                continue;
            };
            sum_exp += (value - max_log_prob).exp();
        }
        if sum_exp <= 0.0 {
            return f32::NEG_INFINITY;
        }
        let result = max_log_prob + sum_exp.ln();
        if let Some(distribution) = emitted_lm_state.distribution() {
            lock_ignoring_poison(&distribution.derived)
                .pending_proxy_log_probs
                .insert(pending.to_string(), result);
        }
        result
    }

    fn compute_pending_first_token_ids<C: ZenzCompatibleInputLanguageModelContext>(
        pending: &str,
        table: &InputTable,
        scorer: &mut LMScorer<'_, C>,
    ) -> Vec<i64> {
        let mut token_ids: BTreeSet<i64> = BTreeSet::new();
        let possible_nexts = Self::possible_next_displays(pending, table);
        if possible_nexts.is_empty() {
            return Vec::new();
        }
        for next in &possible_nexts {
            let Some(first_char) = characters(next).into_iter().next() else {
                continue;
            };
            let first_token = scorer.encode_raw(first_char.as_str());
            if first_token.len() == 1
                && let Some(token_id) = first_token.first()
            {
                token_ids.insert(*token_id);
            }
        }
        token_ids.into_iter().collect()
    }
}
