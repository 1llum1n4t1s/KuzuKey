//! `Zenz/Zenz.swift`

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::super::PrefixConstraint;
use super::zenz_candidate_evaluator::{
    CandidateEvaluationResult, KeptKatakanaWord, PersonalizationModeTuple, ZenzCandidateEvaluator,
};
use super::zenz_context::{ZenzContext, ZenzError, ZenzaiMemoizationCache, lock_ignoring_poison};
use super::zenz_input_text_generator::ZenzInputTextGenerator;
use super::zenz_pure_greedy_decoder::ZenzPureGreedyDecoder;
use super::zenzai_typo_candidate_generator::{
    ExperimentalTypoCorrectionConfig, ZenzaiTypoCandidate, ZenzaiTypoCandidateGenerator,
    ZenzaiTypoGenerationCache,
};
use crate::converter_api::Candidate;
use crate::converter_api::convert_request_options::ZenzaiVersionDependentMode;
use crate::input_management::{ComposingText, InputStyle};
use swift_utils::StringUtils;

/// 同一モデルのnative contextをConverter間で共有する。
///
/// CPU推論を直列化することで、複数Converterが同時に18 MiBのKV cacheを保持する
/// ことを避ける。context内のKV再利用は毎回完全なtoken prefixを照合するため、
/// セッションを跨いでも推論結果には影響しない。
///
/// 元は `NSCache`（`countLimit = 1`）。最後に使った 1 つだけを持つ。
static SHARED_ZENZ_CACHE: Mutex<Option<(String, Arc<Zenz>)>> = Mutex::new(None);

thread_local! {
    /// この thread で `Zenz::candidate_evaluate` を呼んだ回数（本家に無い。ADR-051 の試験用）
    static EVALUATION_COUNT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// この thread で `Zenz::candidate_evaluate`（モデルの推論）を呼んだ回数。
/// 打ちかけの打鍵で推論を省くことを、試験で確かめるために使う。
#[must_use]
pub fn evaluation_count() -> u64 {
    EVALUATION_COUNT.with(std::cell::Cell::get)
}

/// `final class Zenz`
pub struct Zenz {
    pub resource_url: PathBuf,
    zenz_context: Mutex<Option<ZenzContext>>,
}

impl std::fmt::Debug for Zenz {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Zenz")
            .field("resource_url", &self.resource_url)
            .finish_non_exhaustive()
    }
}

impl Zenz {
    /// `shared(resourceURL:)`
    ///
    /// # Errors
    /// モデルまたは context を読めないとき（`NeuralRuntime` が空の実装なら常に）。
    pub fn shared(resource_url: &Path) -> Result<Arc<Self>, ZenzError> {
        let mut cache = lock_ignoring_poison(&SHARED_ZENZ_CACHE);
        let key = resource_url.to_string_lossy().into_owned();
        if let Some((cached_key, cached)) = cache.as_ref()
            && *cached_key == key
        {
            return Ok(Arc::clone(cached));
        }
        let zenz = Arc::new(Self::new(resource_url)?);
        *cache = Some((key, Arc::clone(&zenz)));
        Ok(zenz)
    }

    /// `init(resourceURL:)`
    fn new(resource_url: &Path) -> Result<Self, ZenzError> {
        let absolute =
            std::path::absolute(resource_url).unwrap_or_else(|_| resource_url.to_path_buf());
        let context = ZenzContext::create_context(&absolute.to_string_lossy())?;
        swift_utils::debug!(
            "Loaded model",
            resource_url
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        );
        Ok(Self {
            resource_url: resource_url.to_path_buf(),
            zenz_context: Mutex::new(Some(context)),
        })
    }

    /// `endSession()`
    pub fn end_session(&self) {
        // contextはモデル単位で共有される。各呼び出し時にtoken prefixを照合して
        // 不一致範囲を除去するため、Converter単位のnative context再生成は不要。
    }

    /// `candidateEvaluate(...)`
    ///
    /// 元は `for candidate in candidates { return ... }` で、先頭の候補だけを評価する（そのまま移す）。
    #[expect(
        clippy::too_many_arguments,
        reason = "Swift の関数と同じ引数を同じ順で受ける"
    )]
    pub fn candidate_evaluate(
        &self,
        convert_target: &str,
        convert_target_cursor_position: Option<isize>,
        candidates: &[Candidate],
        request_rich_candidates: bool,
        prefix_constraint: &PrefixConstraint,
        kept_katakana_words: &[KeptKatakanaWord],
        personalization_mode: Option<PersonalizationModeTuple<'_>>,
        version_dependent_config: &ZenzaiVersionDependentMode,
        memoization_cache: &ZenzaiMemoizationCache,
        previous_evaluation_prompt: &mut Option<String>,
    ) -> CandidateEvaluationResult {
        EVALUATION_COUNT.with(|count| count.set(count.get().saturating_add(1)));
        let mut guard = lock_ignoring_poison(&self.zenz_context);
        let Some(zenz_context) = guard.as_mut() else {
            return CandidateEvaluationResult::Error;
        };
        if let Some(candidate) = candidates.first() {
            return ZenzCandidateEvaluator::evaluate(
                zenz_context,
                &convert_target.to_katakana(),
                convert_target_cursor_position,
                candidate,
                request_rich_candidates,
                prefix_constraint,
                kept_katakana_words,
                personalization_mode,
                version_dependent_config,
                memoization_cache,
                previous_evaluation_prompt,
            );
        }
        CandidateEvaluationResult::Error
    }

    /// `predictNextInputText(...)`
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "Swift の関数と同じ引数を同じ順で受ける"
    )]
    pub fn predict_next_input_text(
        &self,
        left_side_context: &str,
        composing_text: &str,
        count: isize,
        min_length: isize,
        max_entropy: Option<f32>,
        version_dependent_config: &ZenzaiVersionDependentMode,
        possible_nexts: &[String],
    ) -> String {
        let mut guard = lock_ignoring_poison(&self.zenz_context);
        let Some(zenz_context) = guard.as_mut() else {
            return String::new();
        };
        ZenzInputTextGenerator::generate(
            zenz_context,
            left_side_context,
            composing_text,
            count,
            min_length,
            max_entropy,
            version_dependent_config,
            possible_nexts,
        )
    }

    /// `pureGreedyDecoding(pureInput:maxCount:)`（`maxCount` の既定は `Int.max`）
    #[must_use]
    pub fn pure_greedy_decoding(&self, pure_input: &str, max_count: isize) -> String {
        let mut guard = lock_ignoring_poison(&self.zenz_context);
        let Some(zenz_context) = guard.as_mut() else {
            return String::new();
        };
        ZenzPureGreedyDecoder::decode(zenz_context, pure_input, max_count)
    }

    /// `generateTypoCandidates(...)`
    #[must_use]
    pub fn generate_typo_candidates(
        &self,
        left_side_context: &str,
        composing_text: &ComposingText,
        input_style: &InputStyle,
        experimental_config: &ExperimentalTypoCorrectionConfig,
        cache: &mut ZenzaiTypoGenerationCache,
    ) -> Vec<ZenzaiTypoCandidate> {
        let mut guard = lock_ignoring_poison(&self.zenz_context);
        let Some(zenz_context) = guard.as_mut() else {
            return Vec::new();
        };
        ZenzaiTypoCandidateGenerator::generate(
            zenz_context,
            left_side_context,
            composing_text,
            input_style,
            experimental_config,
            cache,
        )
    }
}
