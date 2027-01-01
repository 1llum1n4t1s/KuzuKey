//! `ConverterAPI/ConvertRequestOptions.swift`

use std::path::PathBuf;
use std::sync::Arc;

use super::KeyboardLanguage;
use super::kana_kanji_converter::KanaKanjiConverter;
use super::replacer::TextReplacer;
use super::special_conversion::SpecialCandidateProvider;
use crate::conversion_algorithms::zenzai::SentenceModelRef;
use crate::dictionary_management::entry::DicdataElement;
use crate::dictionary_management::learning_type::LearningType;

/// `ConvertRequestOptions.PredictionMode`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PredictionMode {
    AutoMix,
    ManualMix,
    Disabled,
}

impl PredictionMode {
    /// `isEnabled`
    #[must_use]
    pub fn is_enabled(self) -> bool {
        self != Self::Disabled
    }

    /// `shouldMix`
    #[must_use]
    pub fn should_mix(self) -> bool {
        self == Self::AutoMix
    }
}

/// 通常の変換リクエストで classic typo correction をどう扱うかの設定。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypoCorrectionMode {
    /// プラットフォーム既定に従います。
    Automatic,
    /// classic typo correction を常に有効にします。
    Enabled,
    /// typo correction を無効にします。
    Disabled,
}

/// `ConvertRequestOptions.Metadata`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metadata {
    pub version_string: String,
}

impl Metadata {
    /// `init(versionString:)`
    #[must_use]
    pub fn new(version_string: impl Into<String>) -> Self {
        Self {
            version_string: version_string.into(),
        }
    }

    /// `init(appVersionString:)`（非推奨）
    #[must_use]
    pub fn from_app_version_string(app_version_string: &str) -> Self {
        Self {
            version_string: format!("azooKey Version {app_version_string}"),
        }
    }
}

impl Default for Metadata {
    /// `init(versionString: String = "Powererd by AzooKeyKanaKanjiConverter")`（綴りも元のまま）
    fn default() -> Self {
        Self::new("Powererd by AzooKeyKanaKanjiConverter")
    }
}

/// `ConvertRequestOptions.RequestQuery`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestQuery {
    Default,
    /// `.完全一致`
    PerfectMatch,
}

/// Swift の `String?` の `==`（正規等価）の比較用の鍵。
fn opt_key(value: &Option<String>) -> Option<String> {
    value.as_deref().map(|v| swift_utils::nfc(v).into_owned())
}

/// `ConvertRequestOptions.ZenzaiV2DependentMode`。`String` の比較・ハッシュは元と同じ正規等価。
#[derive(Clone, Debug, Eq, Default)]
pub struct ZenzaiV2DependentMode {
    /// プロフィールコンテクスト
    pub profile: Option<String>,
    /// 左側の文字列を文脈として与える
    pub left_side_context: Option<String>,
    /// 文脈の最大長を制約する
    pub max_left_side_context_length: Option<isize>,
}

impl PartialEq for ZenzaiV2DependentMode {
    fn eq(&self, other: &Self) -> bool {
        opt_key(&self.profile) == opt_key(&other.profile)
            && opt_key(&self.left_side_context) == opt_key(&other.left_side_context)
            && self.max_left_side_context_length == other.max_left_side_context_length
    }
}

impl std::hash::Hash for ZenzaiV2DependentMode {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        opt_key(&self.profile).hash(state);
        opt_key(&self.left_side_context).hash(state);
        self.max_left_side_context_length.hash(state);
    }
}

/// `ConvertRequestOptions.ZenzaiV3DependentMode`。`String` の比較・ハッシュは元と同じ正規等価。
#[derive(Clone, Debug, Eq, Default)]
pub struct ZenzaiV3DependentMode {
    pub profile: Option<String>,
    pub topic: Option<String>,
    pub style: Option<String>,
    pub preference: Option<String>,
    pub left_side_context: Option<String>,
    pub right_side_context: Option<String>,
    pub max_left_side_context_length: Option<isize>,
    pub max_right_side_context_length: Option<isize>,
    pub enable_alignment_separator: bool,
}

impl PartialEq for ZenzaiV3DependentMode {
    fn eq(&self, other: &Self) -> bool {
        opt_key(&self.profile) == opt_key(&other.profile)
            && opt_key(&self.topic) == opt_key(&other.topic)
            && opt_key(&self.style) == opt_key(&other.style)
            && opt_key(&self.preference) == opt_key(&other.preference)
            && opt_key(&self.left_side_context) == opt_key(&other.left_side_context)
            && opt_key(&self.right_side_context) == opt_key(&other.right_side_context)
            && self.max_left_side_context_length == other.max_left_side_context_length
            && self.max_right_side_context_length == other.max_right_side_context_length
            && self.enable_alignment_separator == other.enable_alignment_separator
    }
}

impl std::hash::Hash for ZenzaiV3DependentMode {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        opt_key(&self.profile).hash(state);
        opt_key(&self.topic).hash(state);
        opt_key(&self.style).hash(state);
        opt_key(&self.preference).hash(state);
        opt_key(&self.left_side_context).hash(state);
        opt_key(&self.right_side_context).hash(state);
        self.max_left_side_context_length.hash(state);
        self.max_right_side_context_length.hash(state);
        self.enable_alignment_separator.hash(state);
    }
}

/// `ConvertRequestOptions.ZenzaiVersionDependentMode`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ZenzaiVersionDependentMode {
    V2(ZenzaiV2DependentMode),
    V3(ZenzaiV3DependentMode),
}

/// `ConvertRequestOptions.ZenzaiMode.PersonalizationMode`
#[derive(Clone, Debug, PartialEq)]
pub struct PersonalizationMode {
    pub n: isize,
    pub d: f64,
    pub alpha: f32,
    pub base_ngram_language_model: String,
    pub personal_ngram_language_model: String,
}

impl PersonalizationMode {
    /// `init(baseNgramLanguageModel:personalNgramLanguageModel:n:d:alpha:)`（既定値 n: 5, d: 0.75, alpha: 0.5）
    #[must_use]
    pub fn new(
        base_ngram_language_model: impl Into<String>,
        personal_ngram_language_model: impl Into<String>,
        n: isize,
        d: f64,
        alpha: f32,
    ) -> Self {
        Self {
            n,
            d,
            alpha,
            base_ngram_language_model: base_ngram_language_model.into(),
            personal_ngram_language_model: personal_ngram_language_model.into(),
        }
    }
}

/// `ConvertRequestOptions.ZenzaiMode`
#[derive(Clone, Debug, PartialEq)]
pub struct ZenzaiMode {
    pub enabled: bool,
    pub weight_url: PathBuf,
    pub inference_limit: isize,
    pub request_rich_candidates: bool,
    /// ローマ字の打ちかけが残る入力で、打ちかけを除いた読みが前に推論した打鍵の読みと同じなら、
    /// モデルの推論を省き、前の打鍵の先頭の候補を表示に使って結果をそのまま引き継ぐ（本家に無い。ADR-051）。
    /// 打鍵ごとの変換だけで立てる。利用者が明示的に変換するときは立てない。既定は false
    pub defer_pending_input: bool,
    pub personalization_mode: Option<PersonalizationMode>,
    pub version_dependent_mode: ZenzaiVersionDependentMode,
    /// 文を丸ごと変換するモデル（本家に無い。ADR-068）。あれば `weight_url` のモデルの代わりに使う。既定は無し
    pub sentence_model: Option<SentenceModelRef>,
}

impl ZenzaiMode {
    /// `static let off`
    #[must_use]
    pub fn off() -> Self {
        Self {
            enabled: false,
            weight_url: PathBuf::new(),
            inference_limit: 10,
            request_rich_candidates: false,
            defer_pending_input: false,
            personalization_mode: None,
            version_dependent_mode: ZenzaiVersionDependentMode::V3(ZenzaiV3DependentMode::default()),
            sentence_model: None,
        }
    }

    /// `static func on(weight:inferenceLimit:requestRichCandidates:personalizationMode:versionDependentMode:)`
    #[must_use]
    pub fn on(
        weight: PathBuf,
        inference_limit: isize,
        request_rich_candidates: bool,
        personalization_mode: Option<PersonalizationMode>,
        version_dependent_mode: ZenzaiVersionDependentMode,
    ) -> Self {
        Self {
            enabled: true,
            weight_url: weight,
            inference_limit,
            request_rich_candidates,
            defer_pending_input: false,
            personalization_mode,
            version_dependent_mode,
            sentence_model: None,
        }
    }
}

/// `struct ConvertRequestOptions`: 変換リクエストに必要な設定データ
#[derive(Clone)]
pub struct ConvertRequestOptions {
    /// 変換候補の数。上位`N`件までの言語モデル上の妥当性を保証します。
    pub n_best: usize,
    pub require_japanese_prediction: PredictionMode,
    pub require_english_prediction: PredictionMode,
    pub keyboard_language: KeyboardLanguage,
    pub english_candidate_in_roman2kana_input: bool,
    pub full_width_roman_candidate: bool,
    pub half_width_kana_candidate: bool,
    pub learning_type: LearningType,
    pub max_memory_count: i64,
    pub should_reset_memory: bool,
    /// 変換用
    pub text_replacer: TextReplacer,
    pub memory_directory_url: PathBuf,
    pub shared_container_url: PathBuf,
    /// providers to generate "special" candidates such as Unicode conversion.
    pub special_candidate_providers: Vec<Arc<dyn SpecialCandidateProvider>>,
    pub zenzai_mode: ZenzaiMode,
    pub preload_dictionary: bool,
    /// Enable experimental predictive input for Zenzai fallback candidates.
    pub experimental_zenzai_predictive_input: bool,
    /// 通常の変換リクエストで classic typo correction をどう扱うかの設定。
    pub typo_correction_mode: TypoCorrectionMode,
    pub metadata: Option<Metadata>,
    /// プライベートAPI
    pub request_query: RequestQuery,
    /// 変換する読みのすぐ左に確定した単語（本家に無い。ADR-038）。空なら文頭から始まるとみなす。
    /// Zenzai で変換するときは使わない
    pub left_words: Vec<DicdataElement>,
    /// 1 度しか覚えさせていないカタカナを弱く扱うか（本家に無い。ADR-040。既定は真）。
    /// 決めた回数に届くまで覚えさせない使い方では、偽にする
    pub weak_one_off_katakana: bool,
    /// この変換で学習の記憶を参照しないか（本家に無い。既定は偽）。`LearningType::Nothing` と違い、
    /// まだ保存していない学習は消えない
    pub ignore_learning_memory: bool,
}

impl std::fmt::Debug for ConvertRequestOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConvertRequestOptions")
            .field("n_best", &self.n_best)
            .field("zenzai_mode", &self.zenzai_mode)
            .finish_non_exhaustive()
    }
}

impl ConvertRequestOptions {
    /// `init(N_best:requireJapanesePrediction:...:metadata:)`
    ///
    /// 引数は Swift の `init` と同じ順。`specialCandidateProviders` が nil のときは既定の一覧。
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "Swift の init と同じ引数を同じ順で受ける"
    )]
    pub fn new(
        n_best: usize,
        require_japanese_prediction: PredictionMode,
        require_english_prediction: PredictionMode,
        keyboard_language: KeyboardLanguage,
        english_candidate_in_roman2kana_input: bool,
        full_width_roman_candidate: bool,
        half_width_kana_candidate: bool,
        learning_type: LearningType,
        max_memory_count: i64,
        should_reset_memory: bool,
        memory_directory_url: PathBuf,
        shared_container_url: PathBuf,
        text_replacer: TextReplacer,
        special_candidate_providers: Option<Vec<Arc<dyn SpecialCandidateProvider>>>,
        zenzai_mode: ZenzaiMode,
        preload_dictionary: bool,
        experimental_zenzai_predictive_input: bool,
        typo_correction_mode: TypoCorrectionMode,
        metadata: Option<Metadata>,
    ) -> Self {
        if should_reset_memory {
            swift_utils::stdout::print_line(
                "Warning: Passing `shouldResetMemory: true` in `ConvertRequestOptions` is deprecated. Use `KanaKanjiConverter.resetMemory` instead.",
            );
        }
        Self {
            n_best,
            require_japanese_prediction,
            require_english_prediction,
            keyboard_language,
            english_candidate_in_roman2kana_input,
            full_width_roman_candidate,
            half_width_kana_candidate,
            learning_type,
            max_memory_count,
            should_reset_memory,
            text_replacer,
            memory_directory_url,
            shared_container_url,
            special_candidate_providers: special_candidate_providers
                .unwrap_or_else(KanaKanjiConverter::default_special_candidate_providers),
            zenzai_mode,
            preload_dictionary,
            experimental_zenzai_predictive_input,
            typo_correction_mode,
            metadata,
            request_query: RequestQuery::Default,
            left_words: Vec::new(),
            weak_one_off_katakana: true,
            ignore_learning_memory: false,
        }
    }

    /// `static var default`
    ///
    /// 保存先は「動かないダミー」。元は `libraryDirectory`、無ければ `Bundle.main.bundleURL`（Windows では実行ファイルのある場所）。
    #[must_use]
    pub fn default_options() -> Self {
        let bundle_url = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(std::path::Path::to_path_buf))
            .unwrap_or_default();
        Self::new(
            10,
            PredictionMode::AutoMix,
            PredictionMode::AutoMix,
            KeyboardLanguage::JaJP,
            true,
            false,
            false,
            LearningType::InputAndOutput,
            65536,
            false,
            bundle_url.clone(),
            bundle_url,
            TextReplacer::empty(),
            None,
            ZenzaiMode::off(),
            false,
            false,
            TypoCorrectionMode::Automatic,
            None,
        )
    }
}
