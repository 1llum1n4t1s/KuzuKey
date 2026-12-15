//! `Zenz/ZenzCandidateEvaluator.swift`

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Mutex;

use efficient_ngram::EfficientNGram;
use swift_utils::{Character, StringUtils, characters, nfc};

use super::super::PrefixConstraint;
use super::fixed_size_heap::FixedSizeHeap;
use super::heap::HeapOrd;
use super::neural_runtime::NeuralToken;
use super::zenz_context::{ZenzContext, ZenzaiMemoizationCache, lock_ignoring_poison};
use super::zenz_prompt_builder::ZenzPromptBuilder;
use super::{stable_sorted_by, utf8_lossy};
use crate::converter_api::Candidate;
use crate::converter_api::convert_request_options::{
    PersonalizationMode, ZenzaiVersionDependentMode,
};
use crate::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};

/// `CandidateEvaluationResult.AlternativeConstraint`
#[derive(Clone, Debug, PartialEq)]
pub struct AlternativeConstraint {
    pub probability_ratio: f32,
    pub prefix_constraint: Vec<u8>,
}

impl Eq for AlternativeConstraint {}

impl Hash for AlternativeConstraint {
    fn hash<H: Hasher>(&self, state: &mut H) {
        hash_f32(self.probability_ratio, state);
        self.prefix_constraint.hash(state);
    }
}

/// `Float.hash(into:)`（`-0.0` と `0.0` は同じ値）
fn hash_f32<H: Hasher>(value: f32, state: &mut H) {
    let normalized = if value == 0.0 { 0.0_f32 } else { value };
    normalized.to_bits().hash(state);
}

/// `enum CandidateEvaluationResult`
#[derive(Clone, Debug, PartialEq)]
pub enum CandidateEvaluationResult {
    Error,
    Pass {
        score: f32,
        alternative_constraints: Vec<AlternativeConstraint>,
    },
    FixRequired {
        prefix_constraint: Vec<u8>,
    },
    WholeResult(String),
}

impl Eq for CandidateEvaluationResult {}

impl Hash for CandidateEvaluationResult {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Error => {}
            Self::Pass {
                score,
                alternative_constraints,
            } => {
                hash_f32(*score, state);
                alternative_constraints.hash(state);
            }
            Self::FixRequired { prefix_constraint } => prefix_constraint.hash(state),
            Self::WholeResult(text) => text.hash(state),
        }
    }
}

/// モデルが英字で切るように求めても従わない、候補の中のカタカナの語（本家には無い。ADR-034）
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeptKatakanaWord {
    /// 候補の表記の中で語が始まる位置
    pub byte_offset: usize,
    /// 従ってよい英字の語（語の読み全体に当たるもの）。大文字と小文字は区別しない
    pub latin_words: Vec<String>,
}

impl KeptKatakanaWord {
    /// モデルが語の先頭に求めた `piece` が、語を途中で切る英字か
    #[must_use]
    pub fn refuses(&self, piece: &[u8]) -> bool {
        piece.first().is_some_and(u8::is_ascii_alphabetic)
            && !self.latin_words.iter().any(|word| {
                word.as_bytes()
                    .get(..piece.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(piece))
            })
    }
}

/// `ZenzEvaluationCacheKey.CandidateSegment`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CandidateSegment {
    pub word: String,
    pub ruby: String,
    pub is_learned: bool,
    pub is_from_user_dictionary: bool,
}

/// `ZenzEvaluationCacheKey`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ZenzEvaluationCacheKey {
    pub prompt: String,
    pub candidate_text_for_evaluation: String,
    pub original_candidate_text: String,
    pub prefix_constraint: PrefixConstraint,
    pub kept_katakana_words: Vec<KeptKatakanaWord>,
    pub request_rich_candidates: bool,
    pub reuses_addressed_prefix: bool,
    pub candidate_segments: Vec<CandidateSegment>,
}

struct EvaluationEntry {
    result: CandidateEvaluationResult,
    access_index: u64,
}

struct EvaluationCacheState {
    entries: HashMap<ZenzEvaluationCacheKey, EvaluationEntry>,
    access_index: u64,
}

/// `ZenzEvaluationCache`: モデル評価結果を少量だけ保持する、スレッドセーフな LRU キャッシュ。
pub struct ZenzEvaluationCache {
    capacity: isize,
    state: Mutex<EvaluationCacheState>,
}

impl ZenzEvaluationCache {
    /// `init(capacity:)`（上限は 1 以上）
    #[must_use]
    pub fn new(capacity: isize) -> Self {
        Self {
            capacity: capacity.max(1),
            state: Mutex::new(EvaluationCacheState {
                entries: HashMap::new(),
                access_index: 0,
            }),
        }
    }

    /// `value(for:)`
    #[must_use]
    pub fn value(&self, key: &ZenzEvaluationCacheKey) -> Option<CandidateEvaluationResult> {
        let mut state = lock_ignoring_poison(&self.state);
        let access_index = state.access_index.wrapping_add(1);
        let entry = state.entries.get_mut(key)?;
        entry.access_index = access_index;
        let result = entry.result.clone();
        state.access_index = access_index;
        Some(result)
    }

    /// `insert(_:for:)`（入れる前に、満杯なら最も古いものを捨てる）
    pub fn insert(&self, result: CandidateEvaluationResult, key: ZenzEvaluationCacheKey) {
        let mut state = lock_ignoring_poison(&self.state);
        state.access_index = state.access_index.wrapping_add(1);
        if !state.entries.contains_key(&key)
            && isize::try_from(state.entries.len()).is_ok_and(|count| count >= self.capacity)
        {
            let least_recently_used = state
                .entries
                .iter()
                .min_by(|a, b| a.1.access_index.cmp(&b.1.access_index))
                .map(|(key, _)| key.clone());
            if let Some(least_recently_used) = least_recently_used {
                state.entries.remove(&least_recently_used);
            }
        }
        let access_index = state.access_index;
        state.entries.insert(
            key,
            EvaluationEntry {
                result,
                access_index,
            },
        );
    }
}

/// `(mode: PersonalizationMode, base: EfficientNGram, personal: EfficientNGram)?` の中身
pub type PersonalizationModeTuple<'a> = (
    &'a PersonalizationMode,
    &'a EfficientNGram,
    &'a EfficientNGram,
);

#[derive(Clone, Debug)]
struct AlternativeHighProbToken {
    #[expect(dead_code, reason = "元の構造体の項目。順位付けには使われない")]
    token: NeuralToken,
    constraint: Vec<u8>,
    probability_ratio_to_max_prob: f32,
}

impl HeapOrd for AlternativeHighProbToken {
    fn lt(&self, other: &Self) -> bool {
        self.probability_ratio_to_max_prob < other.probability_ratio_to_max_prob
    }
}

#[derive(Clone, Copy, Debug)]
struct TokenAndLogit {
    token: NeuralToken,
    logit: f32,
}

impl HeapOrd for TokenAndLogit {
    fn lt(&self, other: &Self) -> bool {
        self.logit < other.logit
    }
}

fn user_word_metadata() -> DicdataElementMetadata {
    DicdataElementMetadata::IS_LEARNED | DicdataElementMetadata::IS_FROM_USER_DICTIONARY
}

fn is_user_word(element: &DicdataElement) -> bool {
    !(element.metadata & user_word_metadata()).is_empty()
}

/// 文字列の等価（Swift の `==` は正準等価）
fn same_string(a: &str, b: &str) -> bool {
    a == b || nfc(a) == nfc(b)
}

fn join(chars: &[Character]) -> String {
    chars.iter().map(Character::as_str).collect()
}

/// `struct ZenzCandidateEvaluator`
pub struct ZenzCandidateEvaluator;

impl ZenzCandidateEvaluator {
    /// `evaluate(context:input:inputCursorPosition:candidate:requestRichCandidates:prefixConstraint:personalizationMode:versionDependentConfig:memoizationCache:previousEvaluationPrompt:)`
    #[expect(
        clippy::too_many_arguments,
        reason = "Swift の関数と同じ引数を同じ順で受ける"
    )]
    pub fn evaluate(
        context: &mut ZenzContext,
        input: &str,
        input_cursor_position: Option<isize>,
        candidate: &Candidate,
        request_rich_candidates: bool,
        prefix_constraint: &PrefixConstraint,
        kept_katakana_words: &[KeptKatakanaWord],
        personalization_mode: Option<PersonalizationModeTuple<'_>>,
        version_dependent_config: &ZenzaiVersionDependentMode,
        memoization_cache: &ZenzaiMemoizationCache,
        previous_evaluation_prompt: &mut Option<String>,
    ) -> CandidateEvaluationResult {
        // 固定された部分は、表記を左文脈に移し、読みを入力から除いて、残りだけを評価する。
        // モデルは固定された表記が読みを消費したことを知らないので、残したまま評価すると続きの判断がずれる。
        let input_chars = characters(input);
        let Some(fixed_prefix) = prefix_constraint.fixed_prefix.filter(|fixed_prefix| {
            candidate.text.len() >= fixed_prefix.byte_count
                && input_chars.len() >= fixed_prefix.ruby_count
        }) else {
            return Self::evaluate_as_is(
                context,
                input,
                input_cursor_position,
                candidate,
                request_rich_candidates,
                prefix_constraint,
                kept_katakana_words,
                personalization_mode,
                version_dependent_config,
                memoization_cache,
                previous_evaluation_prompt,
            );
        };
        let fixed: Vec<u8> = prefix_constraint
            .constraint
            .iter()
            .take(fixed_prefix.byte_count)
            .copied()
            .collect();
        let mut remaining_candidate = candidate.clone();
        remaining_candidate.text = utf8_lossy(
            candidate
                .text
                .as_bytes()
                .get(fixed_prefix.byte_count..)
                .unwrap_or_default(),
        );
        remaining_candidate.data =
            Self::dropping_fixed_data(&candidate.data, fixed_prefix.byte_count);
        let mut remaining_constraint = prefix_constraint.clone();
        remaining_constraint.constraint = prefix_constraint
            .constraint
            .iter()
            .skip(fixed_prefix.byte_count)
            .copied()
            .collect();
        remaining_constraint.fixed_prefix = None;
        let remaining_katakana_words: Vec<KeptKatakanaWord> = kept_katakana_words
            .iter()
            .filter_map(|word| {
                Some(KeptKatakanaWord {
                    byte_offset: word.byte_offset.checked_sub(fixed_prefix.byte_count)?,
                    latin_words: word.latin_words.clone(),
                })
            })
            .collect();
        let remaining_input = join(
            input_chars
                .get(fixed_prefix.ruby_count..)
                .unwrap_or_default(),
        );
        let ruby_count = isize::try_from(fixed_prefix.ruby_count).unwrap_or(isize::MAX);
        let result = Self::evaluate_as_is(
            context,
            &remaining_input,
            input_cursor_position.map(|position| position - ruby_count),
            &remaining_candidate,
            request_rich_candidates,
            &remaining_constraint,
            &remaining_katakana_words,
            personalization_mode,
            &Self::appending_left_side_context(&utf8_lossy(&fixed), version_dependent_config),
            memoization_cache,
            previous_evaluation_prompt,
        );
        Self::prepending(&fixed, result)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Swift の関数と同じ引数を同じ順で受ける"
    )]
    fn evaluate_as_is(
        context: &mut ZenzContext,
        input: &str,
        input_cursor_position: Option<isize>,
        candidate: &Candidate,
        request_rich_candidates: bool,
        prefix_constraint: &PrefixConstraint,
        kept_katakana_words: &[KeptKatakanaWord],
        personalization_mode: Option<PersonalizationModeTuple<'_>>,
        version_dependent_config: &ZenzaiVersionDependentMode,
        memoization_cache: &ZenzaiMemoizationCache,
        previous_evaluation_prompt: &mut Option<String>,
    ) -> CandidateEvaluationResult {
        swift_utils::debug!("Evaluate", format!("{candidate:?}"));
        let mut user_dictionary_prompt = String::new();
        for item in &candidate.data {
            if item
                .metadata
                .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY)
            {
                user_dictionary_prompt += &format!("{}({})", item.word, item.ruby.to_hiragana());
            }
        }
        let prompt = ZenzPromptBuilder::candidate_evaluation_prompt(
            input,
            input_cursor_position,
            &user_dictionary_prompt,
            version_dependent_config,
        );
        let candidate_text_for_evaluation = Self::candidate_text_for_evaluation(
            &candidate.text,
            input,
            input_cursor_position,
            version_dependent_config,
        );
        let normalized_prompt = context.normalize_for_model(&prompt);
        let reuses_addressed_prefix = previous_evaluation_prompt
            .as_deref()
            .is_some_and(|previous| same_string(previous, &normalized_prompt))
            && !request_rich_candidates;
        // A cache hit must produce the same subsequent incremental-evaluation state
        // as a model evaluation.（元の `defer`）
        let result = Self::evaluate_body(
            context,
            input,
            input_cursor_position,
            candidate,
            request_rich_candidates,
            prefix_constraint,
            kept_katakana_words,
            personalization_mode,
            version_dependent_config,
            memoization_cache,
            &prompt,
            &candidate_text_for_evaluation,
            &normalized_prompt,
            reuses_addressed_prefix,
        );
        *previous_evaluation_prompt = Some(normalized_prompt);
        result
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "元の関数の本体を defer のために切り出したもので、局所変数を引き渡す"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "元の関数をそのまま移した（分割すると元の構造と対応しなくなる）"
    )]
    fn evaluate_body(
        context: &mut ZenzContext,
        input: &str,
        input_cursor_position: Option<isize>,
        candidate: &Candidate,
        request_rich_candidates: bool,
        prefix_constraint: &PrefixConstraint,
        kept_katakana_words: &[KeptKatakanaWord],
        personalization_mode: Option<PersonalizationModeTuple<'_>>,
        _version_dependent_config: &ZenzaiVersionDependentMode,
        memoization_cache: &ZenzaiMemoizationCache,
        prompt: &str,
        candidate_text_for_evaluation: &str,
        normalized_prompt: &str,
        reuses_addressed_prefix: bool,
    ) -> CandidateEvaluationResult {
        let _ = (input, input_cursor_position);
        let cache_key: Option<ZenzEvaluationCacheKey> = if personalization_mode.is_none() {
            Some(ZenzEvaluationCacheKey {
                prompt: prompt.to_string(),
                candidate_text_for_evaluation: candidate_text_for_evaluation.to_string(),
                original_candidate_text: candidate.text.clone(),
                prefix_constraint: prefix_constraint.clone(),
                kept_katakana_words: kept_katakana_words.to_vec(),
                request_rich_candidates,
                reuses_addressed_prefix,
                candidate_segments: candidate
                    .data
                    .iter()
                    .map(|element| CandidateSegment {
                        word: element.word.clone(),
                        ruby: element.ruby.clone(),
                        is_learned: element
                            .metadata
                            .contains(DicdataElementMetadata::IS_LEARNED),
                        is_from_user_dictionary: element
                            .metadata
                            .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY),
                    })
                    .collect(),
            })
        } else {
            None
        };
        if let Some(cache_key) = &cache_key
            && let Some(cached) = memoization_cache.cached_evaluation(cache_key)
        {
            return cached;
        }
        let finish = |result: CandidateEvaluationResult| -> CandidateEvaluationResult {
            if let Some(cache_key) = &cache_key
                && result != CandidateEvaluationResult::Error
            {
                memoization_cache.cache_evaluation(result.clone(), cache_key.clone());
            }
            result
        };

        let prompt_tokens = context.encode_evaluation_prompt(prompt, memoization_cache);
        let candidate_tokens = context.encode(candidate_text_for_evaluation, false, false);
        let addressed_tokens: Vec<NeuralToken> = if reuses_addressed_prefix {
            let mut prefix = String::new();
            for character in characters(&candidate.text) {
                let new_prefix = format!("{prefix}{}", character.as_str());
                if prefix_constraint
                    .constraint
                    .starts_with(new_prefix.as_bytes())
                {
                    prefix = new_prefix;
                } else {
                    break;
                }
            }
            context.encode(&prefix, false, false)
        } else {
            Vec::new()
        };

        let tokens: Vec<NeuralToken> = prompt_tokens
            .iter()
            .chain(candidate_tokens.iter())
            .copied()
            .collect();
        let has_user_word = candidate.data.iter().any(is_user_word);
        // 学習・ユーザ辞書の単語は先頭のtokenで採否を判断し、以降のtokenは表記のまま残す
        let user_word_continuations: Option<Vec<bool>> = if has_user_word {
            let token_byte_counts: Vec<usize> = candidate_tokens
                .iter()
                .map(|token| context.token_to_piece(*token).len())
                .collect();
            Some(Self::user_word_continuations(
                &candidate.data,
                &candidate.text,
                &token_byte_counts,
                |text| context.normalize_for_model(text),
            ))
        } else {
            None
        };
        // 候補の token の番号と、そこから始まるカタカナの語
        let mut kept_words_by_token: HashMap<usize, &KeptKatakanaWord> = HashMap::new();
        if !kept_katakana_words.is_empty() {
            let mut byte_offset = 0_usize;
            let token_offsets: Vec<usize> = candidate_tokens
                .iter()
                .map(|token| {
                    let current = byte_offset;
                    byte_offset += context.token_to_piece(*token).len();
                    current
                })
                .collect();
            for word in kept_katakana_words {
                let Some(before) = candidate.text.get(..word.byte_offset) else {
                    continue;
                };
                let byte_offset = context.normalize_for_model(before).len();
                if let Ok(token_index) = token_offsets.binary_search(&byte_offset) {
                    kept_words_by_token.insert(token_index, word);
                }
            }
        }
        // INFALLIBLE: プロンプトは BOS を含むので 1 トークン以上ある。
        let start_offset = prompt_tokens.len() - 1 + addressed_tokens.len();
        let n_vocab = context.vocab_size();
        let learned_token_priorities: Option<Vec<f32>> = if has_user_word {
            let candidate_learned_tokens: Vec<f32> = candidate
                .data
                .iter()
                .flat_map(|element| {
                    let value = if is_user_word(element) {
                        Self::learning_priority(element).ln()
                    } else {
                        0.0
                    };
                    let count = context.encode(&element.word, false, false).len();
                    std::iter::repeat_n(value, count)
                })
                .collect();
            if candidate_learned_tokens.len() >= candidate_tokens.len() {
                Some(
                    candidate_learned_tokens
                        .into_iter()
                        .take(candidate_tokens.len())
                        .collect(),
                )
            } else {
                let missing = candidate_tokens.len() - candidate_learned_tokens.len();
                Some(
                    candidate_learned_tokens
                        .into_iter()
                        .chain(std::iter::repeat_n(0.0, missing))
                        .collect(),
                )
            }
        } else {
            None
        };

        let mut score: f32 = 0.0;
        let mut alt_tokens =
            FixedSizeHeap::<AlternativeHighProbToken>::new(if request_rich_candidates {
                5
            } else {
                0
            });

        let eos_token = context.eos_token();
        // INFALLIBLE: ロジットの添字は `evaluateTokenRange` の範囲内。範囲外なら Swift も停止する。
        let logit_at = |logits: &[f32], index: usize| -> f32 {
            *super::super::super::trap::at_ref(logits, index)
        };
        let mut evaluate_token_range = |context: &ZenzContext,
                                        range: std::ops::Range<usize>,
                                        logits: &[f32],
                                        logits_start_index: usize|
         -> Option<CandidateEvaluationResult> {
            for i in range {
                let token_id = *super::super::super::trap::at_ref(&tokens, i);
                let start_index = (i - 1 - logits_start_index) * n_vocab;
                let end_index = start_index + n_vocab;
                let mut token_heap =
                    FixedSizeHeap::<TokenAndLogit>::new(if request_rich_candidates {
                        3
                    } else {
                        0
                    });
                let mut max_item: TokenAndLogit;

                if let Some((mode, base_lm, personal_lm)) = personalization_mode
                    && mode.alpha > 0.0
                {
                    let prefix: Vec<i64> = tokens
                        .get(..i)
                        .unwrap_or_default()
                        .iter()
                        .skip(prompt_tokens.len())
                        .map(|token| i64::from(*token))
                        .collect();
                    let base_prob: Vec<f32>;
                    let personal_prob: Vec<f32>;
                    if prefix.is_empty() {
                        base_prob = vec![0.0; n_vocab];
                        personal_prob = base_prob.clone();
                    } else {
                        base_prob = base_lm
                            .bulk_predict(&prefix)
                            .into_iter()
                            .map(|value| (value as f32 + 1e-7).ln())
                            .collect();
                        personal_prob = personal_lm
                            .bulk_predict(&prefix)
                            .into_iter()
                            .map(|value| (value as f32 + 1e-7).ln())
                            .collect();
                    }
                    if request_rich_candidates {
                        for (vocab_index, (lpb, lpp)) in
                            (0..n_vocab).zip(base_prob.iter().zip(personal_prob.iter()))
                        {
                            let personalized_logit = logit_at(logits, start_index + vocab_index)
                                + mode.alpha * (lpp - lpb);
                            token_heap.insert_if_possible(TokenAndLogit {
                                token: to_token(vocab_index),
                                logit: personalized_logit,
                            });
                        }
                        let Some(maximum) = token_heap.max().copied() else {
                            swift_utils::debug!("Max Item could not be found for unknown reason");
                            return Some(CandidateEvaluationResult::Error);
                        };
                        max_item = maximum;
                    } else {
                        let mut maximum = TokenAndLogit {
                            token: 0,
                            logit: logit_at(logits, start_index)
                                + mode.alpha
                                    * (*super::super::super::trap::at_ref(&personal_prob, 0)
                                        - *super::super::super::trap::at_ref(&base_prob, 0)),
                        };
                        for vocab_index in 1..n_vocab {
                            let personalized_logit = logit_at(logits, start_index + vocab_index)
                                + mode.alpha
                                    * (*super::super::super::trap::at_ref(
                                        &personal_prob,
                                        vocab_index,
                                    ) - *super::super::super::trap::at_ref(
                                        &base_prob,
                                        vocab_index,
                                    ));
                            if maximum.logit < personalized_logit {
                                maximum = TokenAndLogit {
                                    token: to_token(vocab_index),
                                    logit: personalized_logit,
                                };
                            }
                        }
                        max_item = maximum;
                    }
                } else if request_rich_candidates {
                    for index in start_index..end_index {
                        token_heap.insert_if_possible(TokenAndLogit {
                            token: to_token(index - start_index),
                            logit: logit_at(logits, index),
                        });
                    }
                    let Some(maximum) = token_heap.max().copied() else {
                        swift_utils::debug!("Max Item could not be found for unknown reason");
                        return Some(CandidateEvaluationResult::Error);
                    };
                    max_item = maximum;
                } else {
                    let mut maximum_token = 0_usize;
                    let mut maximum_logit = logit_at(logits, start_index);
                    for vocab_index in 1..n_vocab {
                        let logit = logit_at(logits, start_index + vocab_index);
                        if maximum_logit < logit {
                            maximum_token = vocab_index;
                            maximum_logit = logit;
                        }
                    }
                    max_item = TokenAndLogit {
                        token: to_token(maximum_token),
                        logit: maximum_logit,
                    };
                }

                let candidate_token_index = i - prompt_tokens.len();
                if max_item.token != token_id
                    && let Some(word) = kept_words_by_token.get(&candidate_token_index)
                {
                    let piece = context.token_to_piece(max_item.token);
                    if word.refuses(&piece) {
                        // カタカナの語を途中で切る英字には従わず、残りの token から選び直す。
                        // 英字の候補は下位に残す
                        let refused = max_item;
                        let mut maximum: Option<TokenAndLogit> = None;
                        for vocab_index in 0..n_vocab {
                            let item = TokenAndLogit {
                                token: to_token(vocab_index),
                                logit: logit_at(logits, start_index + vocab_index),
                            };
                            if maximum.is_none_or(|maximum| maximum.logit < item.logit)
                                && !word.refuses(&context.token_to_piece(item.token))
                            {
                                maximum = Some(item);
                            }
                        }
                        if let Some(maximum) = maximum {
                            max_item = maximum;
                        }
                        if request_rich_candidates {
                            let mut constraint: Vec<u8> =
                                pieces_of(context, tokens.get(..i).unwrap_or_default())
                                    .into_iter()
                                    .skip(normalized_prompt.len())
                                    .collect();
                            constraint.extend(piece);
                            alt_tokens.insert_if_possible(AlternativeHighProbToken {
                                token: refused.token,
                                constraint,
                                probability_ratio_to_max_prob: (refused.logit - max_item.logit)
                                    .exp(),
                            });
                        }
                    }
                }
                let continues_user_word =
                    user_word_continuations
                        .as_ref()
                        .is_some_and(|continuations| {
                            candidate_token_index < continuations.len()
                                && continuations
                                    .get(candidate_token_index)
                                    .copied()
                                    .unwrap_or(false)
                        });
                if max_item.token != token_id && !continues_user_word {
                    if max_item.token == eos_token {
                        let bytes = pieces_of(context, tokens.get(..i).unwrap_or_default());
                        let string = utf8_lossy(&bytes);
                        let whole_result = join(
                            characters(&string)
                                .get(characters(normalized_prompt).len()..)
                                .unwrap_or_default(),
                        );
                        return Some(finish(CandidateEvaluationResult::WholeResult(whole_result)));
                    }
                    let learned_priority =
                        learned_token_priorities.as_ref().map_or(0.0, |priorities| {
                            priorities
                                .get(candidate_token_index)
                                .copied()
                                .unwrap_or(0.0)
                        });
                    // softmaxの正規化項は両辺で相殺されるため、logitのまま比較できる。
                    let token_index = usize::try_from(token_id).unwrap_or(0);
                    let prefer_learned_token = learned_priority > 0.0
                        && max_item.logit
                            < logit_at(logits, start_index + token_index) + learned_priority;
                    if !prefer_learned_token {
                        let mut bytes = pieces_of(context, tokens.get(..i).unwrap_or_default());
                        bytes.extend(context.token_to_piece(max_item.token));
                        return Some(finish(CandidateEvaluationResult::FixRequired {
                            prefix_constraint: bytes
                                .into_iter()
                                .skip(normalized_prompt.len())
                                .collect(),
                        }));
                    }
                } else if !continues_user_word && request_rich_candidates {
                    token_heap.remove_max();
                    let prefix: Vec<u8> = pieces_of(context, tokens.get(..i).unwrap_or_default())
                        .into_iter()
                        .skip(normalized_prompt.len())
                        .collect();
                    for item in token_heap.unordered() {
                        let mut constraint = prefix.clone();
                        constraint.extend(context.token_to_piece(item.token));
                        alt_tokens.insert_if_possible(AlternativeHighProbToken {
                            token: item.token,
                            constraint,
                            probability_ratio_to_max_prob: (item.logit - max_item.logit).exp(),
                        });
                    }
                }
                // この値は順位付けには使われない。正規化項の全語彙走査を避けるため、
                // 等価な順位を持つ未正規化logitを蓄積する。
                score += max_item.logit;
            }
            None
        };

        let first_token_index = start_offset + 1;
        if first_token_index < tokens.len() {
            // token i の判定に必要なのは token i - 1 のlogitsまでなので、
            // 最終候補token自体はdecodeしない。
            let evaluation_tokens = tokens.get(..tokens.len() - 1).unwrap_or_default();
            let Some(logits) = context.evaluation_logits(evaluation_tokens, start_offset) else {
                swift_utils::debug!("logits unavailable");
                return CandidateEvaluationResult::Error;
            };
            if let Some(result) = evaluate_token_range(
                context,
                first_token_index..tokens.len(),
                &logits,
                start_offset,
            ) {
                return result;
            }
        }
        let alternative_constraints =
            stable_sorted_by(alt_tokens.unordered().to_vec(), |a, b| b.lt(a))
                .into_iter()
                .map(|token| AlternativeConstraint {
                    probability_ratio: token.probability_ratio_to_max_prob,
                    prefix_constraint: token.constraint,
                })
                .collect();
        finish(CandidateEvaluationResult::Pass {
            score,
            alternative_constraints,
        })
    }

    /// `candidateTextForEvaluation(candidateText:input:inputCursorPosition:versionDependentConfig:)`
    #[must_use]
    pub fn candidate_text_for_evaluation(
        candidate_text: &str,
        input: &str,
        input_cursor_position: Option<isize>,
        version_dependent_config: &ZenzaiVersionDependentMode,
    ) -> String {
        match version_dependent_config {
            ZenzaiVersionDependentMode::V2(_) => candidate_text.to_string(),
            ZenzaiVersionDependentMode::V3(mode) => {
                if mode.enable_alignment_separator
                    && ZenzPromptBuilder::should_insert_alignment_separator(
                        input,
                        input_cursor_position,
                    )
                {
                    return format!("{candidate_text}{}", ZenzPromptBuilder::ALIGNMENT_SEPARATOR);
                }
                candidate_text.to_string()
            }
        }
    }

    /// 候補の各tokenが、学習・ユーザ辞書の単語の途中から始まるかどうかを返す
    ///
    /// 単語の表記を連結したものが候補の表記と一致しない場合は判定しない
    #[must_use]
    pub fn user_word_continuations(
        data: &[DicdataElement],
        text: &str,
        token_byte_counts: &[usize],
        normalize: impl Fn(&str) -> String,
    ) -> Vec<bool> {
        let joined: String = data.iter().map(|element| element.word.as_str()).collect();
        if !same_string(&joined, text) {
            return vec![false; token_byte_counts.len()];
        }
        let mut user_word_ranges: Vec<std::ops::Range<usize>> = Vec::new();
        let mut word_offset = 0_usize;
        for element in data {
            let byte_count = normalize(&element.word).len();
            if is_user_word(element) {
                user_word_ranges.push(word_offset..word_offset + byte_count);
            }
            word_offset += byte_count;
        }
        let mut token_offset = 0_usize;
        token_byte_counts
            .iter()
            .map(|byte_count| {
                let current = token_offset;
                token_offset += byte_count;
                user_word_ranges
                    .iter()
                    .any(|range| range.start < current && current < range.end)
            })
            .collect()
    }

    /// `data` の先頭から、表記全体が固定部分に収まる要素だけを落とす
    #[must_use]
    pub fn dropping_fixed_data(data: &[DicdataElement], byte_count: usize) -> Vec<DicdataElement> {
        let mut covered_byte_count = 0_usize;
        let mut dropped = 0_usize;
        for element in data {
            let next_covered_byte_count = covered_byte_count + element.word.len();
            if next_covered_byte_count > byte_count {
                break;
            }
            covered_byte_count = next_covered_byte_count;
            dropped += 1;
        }
        data.get(dropped..).unwrap_or_default().to_vec()
    }

    fn appending_left_side_context(
        text: &str,
        config: &ZenzaiVersionDependentMode,
    ) -> ZenzaiVersionDependentMode {
        match config {
            ZenzaiVersionDependentMode::V2(mode) => {
                let mut mode = mode.clone();
                mode.left_side_context = Some(format!(
                    "{}{text}",
                    mode.left_side_context.as_deref().unwrap_or("")
                ));
                ZenzaiVersionDependentMode::V2(mode)
            }
            ZenzaiVersionDependentMode::V3(mode) => {
                let mut mode = mode.clone();
                mode.left_side_context = Some(format!(
                    "{}{text}",
                    mode.left_side_context.as_deref().unwrap_or("")
                ));
                ZenzaiVersionDependentMode::V3(mode)
            }
        }
    }

    /// 固定された表記を除いて評価した結果の制約に、その表記を戻す
    fn prepending(fixed: &[u8], result: CandidateEvaluationResult) -> CandidateEvaluationResult {
        let with_fixed =
            |constraint: Vec<u8>| -> Vec<u8> { fixed.iter().copied().chain(constraint).collect() };
        match result {
            CandidateEvaluationResult::Error => CandidateEvaluationResult::Error,
            CandidateEvaluationResult::Pass {
                score,
                alternative_constraints,
            } => CandidateEvaluationResult::Pass {
                score,
                alternative_constraints: alternative_constraints
                    .into_iter()
                    .map(|alternative| AlternativeConstraint {
                        probability_ratio: alternative.probability_ratio,
                        prefix_constraint: with_fixed(alternative.prefix_constraint),
                    })
                    .collect(),
            },
            CandidateEvaluationResult::FixRequired { prefix_constraint } => {
                CandidateEvaluationResult::FixRequired {
                    prefix_constraint: with_fixed(prefix_constraint),
                }
            }
            CandidateEvaluationResult::WholeResult(whole_result) => {
                CandidateEvaluationResult::WholeResult(format!(
                    "{}{whole_result}",
                    utf8_lossy(fixed)
                ))
            }
        }
    }

    fn learning_priority(data: &DicdataElement) -> f32 {
        // 文字数の長い候補ほど優先的に適用されるようにする
        // 積極的な複合語化の効果を期待
        let count = characters(&data.ruby).len();
        if (1..=4).contains(&count) {
            (count + 2) as f32
        } else if (5..=15).contains(&count) {
            (count * 2) as f32
        } else {
            30.0
        }
    }
}

fn to_token(index: usize) -> NeuralToken {
    // INFALLIBLE: 語彙数は Int32 に収まる（元は `NeuralToken(vocabIndex)` で、収まらなければ停止する）。
    NeuralToken::try_from(index).unwrap_or(NeuralToken::MAX)
}

/// `tokens.reduce(into: []) { $0.append(contentsOf: context.tokenToPiece(token: $1)) }`
fn pieces_of(context: &ZenzContext, tokens: &[NeuralToken]) -> Vec<u8> {
    tokens
        .iter()
        .flat_map(|token| context.token_to_piece(*token))
        .collect()
}
