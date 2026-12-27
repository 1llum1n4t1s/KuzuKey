//! `ConversionAlgorithms/Zenzai/zenzai.swift`（`extension Kana2Kanji`）
//!
//! `PrefixConstraint`・`FixedPrefix` は `zenzai/mod.rs` にある。
//!
//! 元の Windows ビルドは Zenzai のトレイトなしで、モデルを読めない（`Zenz::shared` が必ず失敗する）。
//! このファイルは feature `zenzai` の有無に関わらず同じコードで、モデルを読める場合の変換の本体。

use std::sync::Arc;

use swift_utils::array_utils::has_prefix;
use swift_utils::{StringUtils, characters};

use super::zenz::zenz::Zenz;
use super::zenz::zenz_candidate_evaluator::{
    AlternativeConstraint, CandidateEvaluationResult, KeptKatakanaWord, PersonalizationModeTuple,
};
use super::zenz::zenz_context::{
    ZenzDraftConversion, ZenzDraftConversionCacheKey, ZenzResolvedConversion,
    ZenzResolvedConversionCacheKey, ZenzResolvedLatticeHead, ZenzResolvedLatticeNode,
    ZenzaiMemoizationCache,
};
use super::zenz::zenz_prompt_builder::ZenzPromptBuilder;
use super::{FixedPrefix, PrefixConstraint};
use crate::conversion_algorithms::kana2kanji::Kana2Kanji;
use crate::conversion_algorithms::lattice::{DualIndex, Lattice};
use crate::conversion_algorithms::lattice_node::{LatticeNode, LatticeNodeRef};
use crate::conversion_algorithms::registered_node::RegisteredNode;
use crate::converter_api::Candidate;
use crate::converter_api::convert_request_options::ZenzaiVersionDependentMode;
use crate::dictionary_management::dicdata_store_state::DicdataStoreState;
use crate::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use crate::input_management::{ComposingText, InputStyle};

use super::super::trap::{at_ref, unwrap_or_trap};

/// `Kana2Kanji.ZenzaiCache`
#[derive(Clone)]
pub struct ZenzaiCache {
    pub prefix_constraint: PrefixConstraint,
    pub satisfying_candidate: Option<Candidate>,
    pub evaluated_satisfying_candidate: Option<Candidate>,
    /// 入力の先頭が決まっている候補。読みが入力の先頭に残っている間、表記を固定部分にする。
    pub prefix_candidate: Option<Candidate>,
    pub input_data: ComposingText,
    cached_lattice: Option<Lattice>,
    cached_lattice_input_data: Option<ComposingText>,
}

impl std::fmt::Debug for ZenzaiCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZenzaiCache")
            .field("input_data", &self.input_data)
            .field("prefix_constraint", &self.prefix_constraint)
            .field("satisfying_candidate", &self.satisfying_candidate)
            .field(
                "evaluated_satisfying_candidate",
                &self.evaluated_satisfying_candidate,
            )
            .field("prefix_candidate", &self.prefix_candidate)
            .field("has_cached_lattice", &self.cached_lattice.is_some())
            .finish()
    }
}

fn is_user_word(data: &crate::dictionary_management::entry::DicdataElement) -> bool {
    !(data.metadata
        & (DicdataElementMetadata::IS_LEARNED | DicdataElementMetadata::IS_FROM_USER_DICTIONARY))
        .is_empty()
}

/// 次に何をするか
enum NextAction {
    Return {
        constraint: PrefixConstraint,
        alternative_constraints: Vec<AlternativeConstraint>,
        satisfied: bool,
    },
    Continue,
    Retry(usize),
}

impl ZenzaiCache {
    /// `init(_:constraint:satisfyingCandidate:evaluatedSatisfyingCandidate:prefixCandidate:)`（ラティスなし）
    #[must_use]
    pub fn new(
        input_data: ComposingText,
        constraint: PrefixConstraint,
        satisfying_candidate: Option<Candidate>,
        evaluated_satisfying_candidate: Option<Candidate>,
        prefix_candidate: Option<Candidate>,
    ) -> Self {
        Self::new_with_lattice(
            input_data,
            constraint,
            satisfying_candidate,
            evaluated_satisfying_candidate,
            prefix_candidate,
            None,
        )
    }

    /// `init(_:constraint:satisfyingCandidate:evaluatedSatisfyingCandidate:prefixCandidate:lattice:)`
    #[must_use]
    pub fn new_with_lattice(
        input_data: ComposingText,
        constraint: PrefixConstraint,
        satisfying_candidate: Option<Candidate>,
        evaluated_satisfying_candidate: Option<Candidate>,
        prefix_candidate: Option<Candidate>,
        lattice: Option<Lattice>,
    ) -> Self {
        let cached_lattice_input_data = lattice.as_ref().map(|_| input_data.clone());
        Self {
            input_data,
            prefix_constraint: constraint,
            satisfying_candidate,
            evaluated_satisfying_candidate,
            prefix_candidate,
            cached_lattice: lattice,
            cached_lattice_input_data,
        }
    }

    /// 共有済みの変換結果を使う場合、現在の制約だけを更新し、直近の完全な
    /// ラティスは次の未キャッシュ入力の差分構築用アンカーとして保持する。
    #[must_use]
    pub fn updating_result(
        &self,
        new_input_data: &ComposingText,
        constraint: PrefixConstraint,
        satisfying_candidate: Candidate,
    ) -> Self {
        Self {
            input_data: new_input_data.clone(),
            prefix_constraint: constraint,
            satisfying_candidate: Some(satisfying_candidate.clone()),
            evaluated_satisfying_candidate: Some(satisfying_candidate),
            prefix_candidate: self.prefix_candidate_remaining_in(new_input_data),
            cached_lattice: self.cached_lattice.clone(),
            cached_lattice_input_data: self.cached_lattice_input_data.clone(),
        }
    }

    /// 先頭の候補を設定し、以降の変換で先頭の制約として使う。
    /// 直近のラティスは差分構築用に保持する。
    #[must_use]
    pub fn setting_prefix_candidate(&self, candidate: &Candidate) -> Self {
        Self {
            input_data: self.input_data.clone(),
            prefix_constraint: self.prefix_constraint.clone(),
            satisfying_candidate: Some(candidate.clone()),
            evaluated_satisfying_candidate: Some(candidate.clone()),
            prefix_candidate: Some(candidate.clone()),
            cached_lattice: self.cached_lattice.clone(),
            cached_lattice_input_data: self.cached_lattice_input_data.clone(),
        }
    }

    /// `getNewConstraint(for:)`
    #[must_use]
    pub fn get_new_constraint(&self, new_input_data: &ComposingText) -> PrefixConstraint {
        self.fixing_prefix(
            &self.get_replaceable_constraint(new_input_data),
            new_input_data,
        )
    }

    /// `prefixCandidate(remainingIn:)`
    ///
    /// 先頭の候補の読みが入力の先頭にそのまま残っていればその候補。残っていなければ nil で、以降は引き継がない。
    #[must_use]
    pub fn prefix_candidate_remaining_in(
        &self,
        new_input_data: &ComposingText,
    ) -> Option<Candidate> {
        let prefix_candidate = self.prefix_candidate.as_ref()?;
        let ruby: String = prefix_candidate
            .data
            .iter()
            .map(|element| element.ruby.as_str())
            .collect();
        if !has_prefix(
            &characters(&new_input_data.convert_target().to_katakana()),
            &characters(&ruby),
        ) {
            return None;
        }
        Some(prefix_candidate.clone())
    }

    /// 先頭の候補の読みが入力の先頭にそのまま残っている間、その表記を固定部分にする。
    /// 制約が表記で始まっていればその長さを固定し、始まっていなければ表記で置き換える。
    fn fixing_prefix(
        &self,
        constraint: &PrefixConstraint,
        new_input_data: &ComposingText,
    ) -> PrefixConstraint {
        let Some(prefix_candidate) = self.prefix_candidate_remaining_in(new_input_data) else {
            return constraint.clone();
        };
        let fixed: Vec<u8> = prefix_candidate
            .data
            .iter()
            .flat_map(|element| element.word.bytes())
            .collect();
        let ruby: String = prefix_candidate
            .data
            .iter()
            .map(|element| element.ruby.as_str())
            .collect();
        let fixed_prefix = FixedPrefix {
            byte_count: fixed.len(),
            ruby_count: characters(&ruby).len(),
        };
        if constraint.constraint.starts_with(&fixed) {
            let mut fixed_constraint = constraint.clone();
            fixed_constraint.fixed_prefix = Some(fixed_prefix);
            return fixed_constraint;
        }
        PrefixConstraint::new(fixed, false, false, Some(fixed_prefix))
    }

    /// ローマ字の打ちかけが残る間の、表示用の制約（本家に無い。ADR-051）。
    ///
    /// `get_new_constraint` と違い、最後の語も落とさない。モデルで評価し直さず、前の打鍵の先頭の候補を
    /// そのまま見せるため。前の候補が無ければ、前の制約を使う。
    #[must_use]
    pub fn get_display_constraint(&self, new_input_data: &ComposingText) -> PrefixConstraint {
        self.fixing_prefix(
            &self.replaceable_constraint(new_input_data, true),
            new_input_data,
        )
    }

    /// 入力から末尾の打ちかけ `dropped_suffix_count` 字を除いた読みが、このキャッシュを作った入力の読みと
    /// 同じか。同じなら、打ちかけの打鍵はこのキャッシュをそのまま残してよい（ADR-051）。
    #[must_use]
    pub fn continues_with_pending_input(
        &self,
        new_input_data: &ComposingText,
        dropped_suffix_count: usize,
    ) -> bool {
        let reading = characters(new_input_data.convert_target());
        reading
            .get(..reading.len().saturating_sub(dropped_suffix_count))
            .is_some_and(|base| base == characters(self.input_data.convert_target()).as_slice())
    }

    /// 打ちかけの打鍵が次の打鍵へ残すキャッシュ。打ちかけの打鍵はなかったものとして、前のキャッシュのまま
    /// にする（次のかなが確定する打鍵は、かなを 1 字ずつ打った場合と同じになる。ADR-051）。
    #[must_use]
    pub fn for_pending_input(&self) -> Self {
        self.clone()
    }

    /// モデルの評価で置き換わりうる制約。
    fn get_replaceable_constraint(&self, new_input_data: &ComposingText) -> PrefixConstraint {
        self.replaceable_constraint(new_input_data, false)
    }

    /// `keeps_last_word` が false なら、最後の語は打ち途中の読みで選んだ表記のことがあるので引き継がない（ADR-032）。
    fn replaceable_constraint(
        &self,
        new_input_data: &ComposingText,
        keeps_last_word: bool,
    ) -> PrefixConstraint {
        if let Some(satisfying_candidate) = &self.satisfying_candidate {
            let mut current = characters(&new_input_data.convert_target().to_katakana());
            let mut words: Vec<&str> = Vec::new();
            for item in &satisfying_candidate.data {
                let ruby = characters(&item.ruby);
                if has_prefix(&current, &ruby) {
                    words.push(&item.word);
                    current.drain(..ruby.len().min(current.len()));
                }
            }
            if !keeps_last_word {
                words.pop();
            }
            PrefixConstraint::from_bytes(words.concat().into_bytes())
        } else if has_prefix(
            &characters(new_input_data.convert_target()),
            &characters(self.input_data.convert_target()),
        ) {
            // hasEOSの場合は落とすために改めて作り直す
            PrefixConstraint::from_bytes(self.prefix_constraint.constraint.clone())
        } else {
            PrefixConstraint::from_bytes(Vec::new())
        }
    }

    /// `getPreprocessedLattice(for:kanaKanji:dicdataStoreState:)`
    pub fn get_preprocessed_lattice(
        &self,
        new_input_data: &ComposingText,
        kana_kanji: &mut Kana2Kanji,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Option<Lattice> {
        let (Some(cached_lattice), Some(cached_lattice_input_data)) =
            (&self.cached_lattice, &self.cached_lattice_input_data)
        else {
            return None;
        };

        // 同じComposingTextなら既存のlatticeをそのまま返す
        if new_input_data.input() == cached_lattice_input_data.input()
            && new_input_data.convert_target() == cached_lattice_input_data.convert_target()
        {
            cached_lattice.reset_node_states();
            return Some(cached_lattice.clone());
        }

        // 逐次入力の場合は差分更新でlatticeを構築
        Some(kana_kanji.build_lattice_with_incremental_cache(
            new_input_data,
            new_input_data.input().len(),
            characters(new_input_data.convert_target()).len(),
            Some((cached_lattice_input_data, cached_lattice)),
            dicdata_store_state,
        ))
    }
}

/// `lattice[index: .bothIndex(inputIndex: 0, surfaceIndex: 0)].map { ZenzResolvedLatticeNode(...) }`
fn resolved_lattice_head(lattice: &Lattice) -> Arc<ZenzResolvedLatticeHead> {
    let nodes = lattice
        .at(DualIndex::BothIndex {
            input_index: 0,
            surface_index: 0,
        })
        .iter()
        .map(|node| {
            let node = node.lock();
            ZenzResolvedLatticeNode {
                data: node.data.clone(),
                range: node.range,
                one_off_katakana: node.one_off_katakana,
            }
        })
        .collect();
    Arc::new(ZenzResolvedLatticeHead::new(nodes))
}

/// 全文経路とは別にprocessResultが参照する先頭辞書ノードだけを復元する。
/// 可変な探索状態を持つラティス本体は共有しない。
fn restored_lattice(head: &ZenzResolvedLatticeHead, lattice_input_data: &ComposingText) -> Lattice {
    Lattice::with_raw_nodes(
        lattice_input_data.input().len(),
        characters(lattice_input_data.convert_target()).len(),
        vec![
            head.nodes
                .iter()
                .map(|node| {
                    let mut restored = LatticeNode::new(node.data.clone(), node.range);
                    restored.one_off_katakana = node.one_off_katakana;
                    restored
                })
                .collect::<Vec<LatticeNode>>(),
        ],
    )
}

/// 英字で始まる ASCII の表記か（「K.」のような記号を含むものも）
fn is_latin_word(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_alphabetic()) && word.is_ascii()
}

/// かなか漢字を含む表記の語か
fn is_japanese_word(element: &DicdataElement) -> bool {
    element
        .word
        .chars()
        .any(|c| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | '一'..='龯' | '々'))
}

/// 読みのままのカタカナの語か
fn is_katakana_word(element: &DicdataElement) -> bool {
    element.word == element.ruby
        && !element.word.is_empty()
        && element
            .word
            .chars()
            .all(|c| matches!(c, 'ァ'..='ヺ' | 'ー'))
}

/// モデルが辞書の 1 語を途中で切る語として選びうる、読みのままのカタカナか英字の語
fn can_split_word(element: &DicdataElement) -> bool {
    (is_latin_word(&element.word) || is_katakana_word(element)) && !is_user_word(element)
}

/// 制約なしの変換 `draft` の日本語の 1 語を、`carried` が途中で切って英字か読みのままのカタカナの語に
/// していれば、その語までを `draft` の表記に戻して返す（「ランタイム」に対する「LAN」+「タイム」なら
/// 「ランタイム」まで、「敬具」に対する「ケイ」+「具」なら「敬具」まで）。本家には無い判定（ADR-034、ADR-041）。
///
/// その語より前は `carried` の表記にする（辞書だけの変換より、モデルが選んだ表記を残す）。
/// 語の切れ目が違うだけで表記が同じもの、読み全体を置き換える語（「ウィンドウズ」に対する「Windows」、
/// 「敬具」に対する「ケイグ」）、ユーザー辞書の語・学習した語は対象にしない。
#[must_use]
pub fn word_split_by_model(draft: &Candidate, carried: &Candidate) -> Option<String> {
    let mut japanese_words: Vec<(usize, usize, &str)> = Vec::new();
    let mut start = 0_usize;
    for element in &draft.data {
        let end = start + characters(&element.ruby).len();
        if is_japanese_word(element) {
            japanese_words.push((start, end, &element.word));
        }
        start = end;
    }
    let mut text = String::new();
    let mut start = 0_usize;
    for element in &carried.data {
        let end = start + characters(&element.ruby).len();
        if can_split_word(element)
            && let Some(&(_, _, word)) = japanese_words
                .iter()
                .find(|&&(word_start, word_end, _)| word_start == start && end < word_end)
        {
            let restored = format!("{text}{word}");
            let original: String = carried.data.iter().map(|item| item.word.as_str()).collect();
            // 表記が変わらないなら戻さない（戻すと同じ候補を作り直し続ける）
            if !original.starts_with(&restored) {
                return Some(restored);
            }
        }
        text += &element.word;
        start = end;
    }
    None
}

/// `candidate` のカタカナの語と、その読み全体に当たる英字の語（ADR-034）。
/// ユーザー辞書の語と学習した語の英字は、カタカナの語の途中で終わるものも含める。
fn kept_katakana_words(candidate: &Candidate, lattice: &Lattice) -> Vec<KeptKatakanaWord> {
    let mut words: Vec<(KeptKatakanaWord, &str)> = Vec::new();
    let mut byte_offset = 0_usize;
    for element in &candidate.data {
        if is_katakana_word(element) {
            let word = KeptKatakanaWord {
                byte_offset,
                latin_words: Vec::new(),
            };
            words.push((word, &element.ruby));
        }
        byte_offset += element.word.len();
    }
    if words.is_empty() {
        return Vec::new();
    }
    for nodes in lattice.iter() {
        for node in nodes.iter() {
            let node = node.lock();
            if !node
                .data
                .word
                .starts_with(|c: char| c.is_ascii_alphabetic())
            {
                continue;
            }
            let is_user_word = is_user_word(&node.data);
            for (word, ruby) in &mut words {
                if (node.data.ruby.starts_with(*ruby)
                    || (is_user_word && ruby.starts_with(&node.data.ruby)))
                    && !word.latin_words.contains(&node.data.word)
                {
                    word.latin_words.push(node.data.word.clone());
                }
            }
        }
    }
    words.into_iter().map(|(word, _)| word).collect()
}

/// `(Int, Candidate)?` の最良（`value` が厳密に大きいものだけが置き換える）
fn best_candidate(candidates: &[Candidate]) -> Option<(usize, Candidate)> {
    let mut best: Option<(usize, Candidate)> = None;
    for (i, cand) in candidates.iter().enumerate() {
        match &best {
            Some((_, c)) if cand.value > c.value => best = Some((i, cand.clone())),
            Some(_) => {}
            None => best = Some((i, cand.clone())),
        }
    }
    best
}

impl Kana2Kanji {
    /// zenzaiシステムによる完全変換。
    #[expect(
        clippy::too_many_arguments,
        reason = "Swift の関数と同じ引数を同じ順で受ける"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "元の関数をそのまま移した（入れ子の制御構造が長い）"
    )]
    pub fn all_zenzai(
        &mut self,
        input_data: &ComposingText,
        zenz: &Zenz,
        zenzai_cache: Option<&ZenzaiCache>,
        zenzai_memoization_cache: &ZenzaiMemoizationCache,
        inference_limit: isize,
        request_rich_candidates: bool,
        personalization_mode: Option<PersonalizationModeTuple<'_>>,
        version_dependent_config: &ZenzaiVersionDependentMode,
        defer_pending_input: bool,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> (LatticeNodeRef, Lattice, ZenzaiCache) {
        let lattice_input_data = Self::zenzai_lattice_input_data(input_data);
        let zenz_input_cursor_position = Self::zenzai_input_cursor_position(input_data);
        let input_style = input_data
            .input()
            .last()
            .map_or(InputStyle::Direct, |element| element.input_style.clone());
        // ローマ字の打ちかけが残る打鍵は、推論せず、前の打鍵の先頭の候補を表示に使って結果を引き継ぐ（ADR-051）
        if defer_pending_input
            && personalization_mode.is_none()
            && let Some(zenzai_cache) = zenzai_cache
            && let Some(deferred) =
                self.all_zenzai_for_pending_input(input_data, zenzai_cache, dicdata_store_state)
        {
            return deferred;
        }
        let defers_evaluation_for_pending_input = !request_rich_candidates
            && personalization_mode.is_none()
            && self
                .resolve_predictive_input_source(input_data, &input_style)
                .dropped_suffix_count
                > 0;
        let mut constraint = zenzai_cache.map_or_else(
            || PrefixConstraint::from_bytes(Vec::new()),
            |cache| cache.get_new_constraint(&lattice_input_data),
        );
        let prefix_candidate =
            zenzai_cache.and_then(|cache| cache.prefix_candidate_remaining_in(&lattice_input_data));
        let resolved_conversion_cache_key: Option<ZenzResolvedConversionCacheKey> =
            if !request_rich_candidates
                && personalization_mode.is_none()
                && dicdata_store_state.can_share_static_conversion_results()
            {
                Some(ZenzResolvedConversionCacheKey {
                    input: lattice_input_data.input().to_vec(),
                    convert_target: lattice_input_data.convert_target().to_string(),
                    convert_target_cursor_position: zenz_input_cursor_position,
                    keyboard_language: dicdata_store_state.keyboard_language,
                    version_dependent_config: version_dependent_config.clone(),
                    prefix_constraint: constraint.clone(),
                    inference_limit,
                })
            } else {
                None
            };
        if let Some(key) = &resolved_conversion_cache_key
            && let Some(cached) = zenzai_memoization_cache.cached_resolved_conversion(key)
        {
            let lattice = restored_lattice(&cached.result_lattice_head, &lattice_input_data);
            let eos_node = LatticeNode::eos_node();
            eos_node.lock().prevs.clone_from(&cached.result_prevs);
            let next_cache = if let Some(zenzai_cache) = zenzai_cache {
                zenzai_cache.updating_result(
                    &lattice_input_data,
                    cached.prefix_constraint.clone(),
                    cached.satisfying_candidate.clone(),
                )
            } else {
                ZenzaiCache::new(
                    lattice_input_data.clone(),
                    cached.prefix_constraint.clone(),
                    Some(cached.satisfying_candidate.clone()),
                    Some(cached.satisfying_candidate.clone()),
                    None,
                )
            };
            return (eos_node, lattice, next_cache);
        }
        swift_utils::debug!("initial constraint", format!("{constraint:?}"));
        let eos_node = LatticeNode::eos_node();
        let mut lattice = Lattice::new();
        let mut lattice_is_complete = true;
        let mut constructed_candidates: Vec<(RegisteredNode, Candidate)> = Vec::new();
        let mut inserted_candidates: Vec<(RegisteredNode, Candidate)> = Vec::new();
        let make_cache = |lattice: &Lattice,
                          lattice_is_complete: bool,
                          constraint: PrefixConstraint,
                          satisfying_candidate: Option<Candidate>,
                          evaluated_satisfying_candidate: Option<Candidate>|
         -> ZenzaiCache {
            ZenzaiCache::new_with_lattice(
                lattice_input_data.clone(),
                constraint,
                satisfying_candidate,
                evaluated_satisfying_candidate,
                prefix_candidate.clone(),
                lattice_is_complete.then(|| lattice.clone()),
            )
        };
        let mut inference_limit = inference_limit;
        let mut draft_iteration: usize = 0;
        // 英字やカタカナが日本語の語を途中で切っていないかを確かめるための比べる相手（ADR-034、ADR-041）。
        // そういう語がある候補が出たときだけ作る
        let mut unconstrained_draft: Option<Candidate> = None;
        // 前の推論の後に採った戻し。戻しは推論の回数を減らさないので、同じものは次の推論まで採らない
        let mut restored_since_inference: Vec<Vec<u8>> = Vec::new();
        // Only reuse an evaluated prefix within this search. Prediction can evaluate the
        // same reading under a different constraint using the same model context.
        let mut previous_evaluation_prompt: Option<String> = None;

        // 元の `defer { eosNode.prevs = insertedCandidates.map(\.0) }` は、ここから先の全ての return で実行される。
        let cache: ZenzaiCache = 'search: loop {
            // 学習・ユーザ辞書・personalizationの影響がなく、入力と制約が完全一致する
            // 初回draftだけを共有する。後続draftは直前の探索状態に依存するため対象外。
            let draft_cache_key: Option<ZenzDraftConversionCacheKey> = if draft_iteration == 0
                && !request_rich_candidates
                && personalization_mode.is_none()
                && dicdata_store_state.can_share_static_conversion_results()
            {
                Some(ZenzDraftConversionCacheKey {
                    input: lattice_input_data.input().to_vec(),
                    convert_target: lattice_input_data.convert_target().to_string(),
                    convert_target_cursor_position: zenz_input_cursor_position,
                    keyboard_language: dicdata_store_state.keyboard_language,
                    version_dependent_config: version_dependent_config.clone(),
                    prefix_constraint: constraint.clone(),
                })
            } else {
                None
            };
            let cached_draft: Option<ZenzDraftConversion> = draft_cache_key
                .as_ref()
                .and_then(|key| zenzai_memoization_cache.cached_draft_conversion(key));
            let preprocessed_lattice: Option<Lattice> = if cached_draft.is_some() {
                None
            } else if !lattice.is_empty() {
                // 今回の`all_zenzai`の呼び出し内部で使われているキャッシュ（lattice）が存在する場合はそちらを優先する
                lattice.reset_node_states();
                Some(lattice.clone())
            } else {
                // latticeがまだemptyの場合、zenzaiCache側に存在するキャッシュの活用を試みる
                zenzai_cache.and_then(|cache| {
                    cache.get_preprocessed_lattice(&lattice_input_data, self, dicdata_store_state)
                })
            };
            let (draft_result, draft_lattice): (LatticeNodeRef, Lattice) =
                if let Some(cached_draft) = &cached_draft {
                    let cached_lattice =
                        restored_lattice(&cached_draft.result_lattice_head, &lattice_input_data);
                    let cached_result = LatticeNode::eos_node();
                    cached_result
                        .lock()
                        .prevs
                        .clone_from(&cached_draft.result_prevs);
                    // processResultが参照する先頭ノードだけを復元しているため、
                    // 後続draftのpreprocessed latticeとしては利用できない。
                    lattice_is_complete = false;
                    (cached_result, cached_lattice)
                } else if constraint.is_empty() {
                    self.kana2lattice_all(
                        &lattice_input_data,
                        2,
                        false,
                        preprocessed_lattice,
                        dicdata_store_state,
                    )
                } else {
                    // rich候補を要求しない通常モードでは最良経路しか消費しない。
                    // rich候補用の代替制約探索では従来どおり3-bestを保持する。
                    let constrained_n_best = if request_rich_candidates { 3 } else { 1 };
                    self.kana2lattice_all_with_prefix_constraint(
                        &lattice_input_data,
                        constrained_n_best,
                        &constraint,
                        preprocessed_lattice,
                        dicdata_store_state,
                    )
                };
            if let Some(draft_cache_key) = draft_cache_key
                && cached_draft.is_none()
            {
                zenzai_memoization_cache.cache_draft_conversion(
                    ZenzDraftConversion {
                        result_prevs: draft_result.lock().prevs.clone(),
                        result_lattice_head: resolved_lattice_head(&draft_lattice),
                    },
                    draft_cache_key,
                );
            }
            if lattice.is_empty() {
                // 初回のみ
                lattice = draft_lattice;
            }
            let mut draft_prevs: Vec<RegisteredNode> = draft_result.lock().prevs.clone();
            let mut candidates: Vec<Candidate> = draft_result
                .lock()
                .get_candidate_data()
                .iter()
                .map(|data| self.process_clause_candidate(data))
                .collect();
            constructed_candidates
                .extend(draft_prevs.iter().cloned().zip(candidates.iter().cloned()));
            let mut best = best_candidate(&candidates);
            if let Some((index, _)) = &best
                && let Some((node, candidate)) =
                    self.respelled_draft(at_ref(&draft_prevs, *index), &lattice, &constraint)
            {
                best = Some((candidates.len(), candidate.clone()));
                candidates.push(candidate);
                draft_prevs.push(node);
            }
            draft_iteration += 1;
            let Some((mut index, mut candidate)) = best else {
                swift_utils::debug!("best was not found!");
                // Emptyの場合
                // 制約が満たせない場合は無視する
                break 'search make_cache(
                    &lattice,
                    lattice_is_complete,
                    PrefixConstraint::from_bytes(Vec::new()),
                    None,
                    None,
                );
            };

            'review: loop {
                // 下書きのキャッシュから戻したラティスには先頭の語しか無く、カタカナの語を切る英字を
                // 見分けられないので、全体を作り直す（ADR-034）
                if !lattice_is_complete && candidate.data.iter().any(is_katakana_word) {
                    lattice = Lattice::new();
                    lattice_is_complete = true;
                    continue 'search;
                }
                // 前の打鍵から引き継いだ語も、モデルが今回求めた語も比べる。モデルが推論で同じ表記を求め直しても
                // 戻す。停止は、推論の回数に限りがあることと、推論の間に同じ戻しを二度採らないことで保証する
                // 最後の語は、比べる相手の語の終わりより先に終わらない（`word_split_by_model` の `end < word_end`）
                // ので、最後の語だけが当たるときは、制約なしの変換を作らない
                let may_split_word = candidate
                    .data
                    .split_last()
                    .is_some_and(|(_, rest)| rest.iter().any(can_split_word));
                if may_split_word && unconstrained_draft.is_none() {
                    let (draft_result, _) = self.kana2lattice_all(
                        &lattice_input_data,
                        1,
                        false,
                        None,
                        dicdata_store_state,
                    );
                    let drafts: Vec<Candidate> = draft_result
                        .lock()
                        .get_candidate_data()
                        .iter()
                        .map(|data| self.process_clause_candidate(data))
                        .collect();
                    unconstrained_draft = best_candidate(&drafts).map(|(_, draft)| draft);
                }
                if may_split_word
                    && let Some(draft) = &unconstrained_draft
                    && let Some(kept) = word_split_by_model(draft, &candidate)
                    && constraint.fixed_prefix.is_none_or(|fixed| {
                        constraint
                            .constraint
                            .get(..fixed.byte_count)
                            .is_some_and(|fixed| kept.as_bytes().starts_with(fixed))
                    })
                    && !restored_since_inference
                        .iter()
                        .any(|restored| restored.as_slice() == kept.as_bytes())
                {
                    restored_since_inference.push(kept.as_bytes().to_vec());
                    constraint.constraint = kept.into_bytes();
                    constraint.has_eos = false;
                    if !lattice_is_complete {
                        lattice = Lattice::new();
                        lattice_is_complete = true;
                    }
                    continue 'search;
                }
                // resultsを更新
                // ここでN-Bestも並び変えていることになる
                inserted_candidates
                    .insert(0, (at_ref(&draft_prevs, index).clone(), candidate.clone()));
                if inference_limit == 0 {
                    swift_utils::debug!(
                        "inference limit!",
                        candidate.text.clone(),
                        "is used for excuse"
                    );
                    // When inference occurs more than maximum times, then just return result at this point
                    break 'search make_cache(
                        &lattice,
                        lattice_is_complete,
                        constraint.clone(),
                        Some(candidate.clone()),
                        None,
                    );
                }
                if defers_evaluation_for_pending_input {
                    // ローマ字表で未確定のsuffixは、次のキーでかなへ置換される。
                    // モデルが未確定ASCIIを評価しても結果を再利用できないため、
                    // かな列が確定するまで評価を省略する。未評価のdraftは制約へ
                    // 昇格させず、現在の入力にも適用できた直前のLM承認候補だけを
                    // stable prefixとして引き継ぐ。
                    let evaluated_candidate = if constraint.is_empty() {
                        None
                    } else {
                        zenzai_cache.and_then(|cache| cache.evaluated_satisfying_candidate.clone())
                    };
                    break 'search make_cache(
                        &lattice,
                        lattice_is_complete,
                        constraint.clone(),
                        evaluated_candidate.clone(),
                        evaluated_candidate,
                    );
                }
                let review_result = zenz.candidate_evaluate(
                    input_data.convert_target(),
                    zenz_input_cursor_position,
                    std::slice::from_ref(&candidate),
                    request_rich_candidates,
                    &constraint,
                    &kept_katakana_words(&candidate, &lattice),
                    personalization_mode,
                    version_dependent_config,
                    zenzai_memoization_cache,
                    &mut previous_evaluation_prompt,
                );
                inference_limit -= 1;
                restored_since_inference.clear();
                let next_action = Self::review(index, &candidates, review_result, &mut constraint);
                match next_action {
                    NextAction::Return {
                        constraint: returned_constraint,
                        alternative_constraints,
                        satisfied,
                    } => {
                        // 元は `case .return(let constraint, ...)` で外側の `constraint` を隠す
                        let constraint = returned_constraint;
                        if request_rich_candidates {
                            // alternativeConstraintsに従い、insertedCandidatesにデータを追加する
                            for alternative_constraint in alternative_constraints
                                .iter()
                                .rev()
                                .filter(|item| item.probability_ratio > 0.25)
                            {
                                let normalized_alternative_constraint =
                                    Self::normalized_zenz_constraint(
                                        &alternative_constraint.prefix_constraint,
                                        false,
                                        false,
                                        None,
                                    );
                                // constructed candidatesのうちalternativeConstraint.prefixConstraintを満たすものを列挙する
                                let mut most_likely_candidate: Option<&(
                                    RegisteredNode,
                                    Candidate,
                                )> = None;
                                for item in constructed_candidates.iter().filter(|item| {
                                    Self::candidate_satisfies(
                                        &item.1,
                                        &normalized_alternative_constraint,
                                    )
                                }) {
                                    // `max { $0.1.value < $1.1.value }`: 同点は先に出たもの
                                    match most_likely_candidate {
                                        Some(current) if current.1.value < item.1.value => {
                                            most_likely_candidate = Some(item);
                                        }
                                        Some(_) => {}
                                        None => most_likely_candidate = Some(item),
                                    }
                                }
                                if let Some(most_likely_candidate) = most_likely_candidate.cloned()
                                {
                                    // 0番目は最良候補
                                    let at = 1.min(inserted_candidates.len());
                                    inserted_candidates.insert(at, most_likely_candidate);
                                } else if alternative_constraint.probability_ratio > 0.5 {
                                    // 十分に高い確率の場合、変換器を実際に呼び出して候補を作ってもらう
                                    lattice.reset_node_states();
                                    let (alt_result, _alt_lattice) = self
                                        .kana2lattice_all_with_prefix_constraint(
                                            &lattice_input_data,
                                            3,
                                            &normalized_alternative_constraint,
                                            Some(lattice.clone()),
                                            dicdata_store_state,
                                        );
                                    let alt_prevs: Vec<RegisteredNode> =
                                        alt_result.lock().prevs.clone();
                                    let alt_candidates: Vec<Candidate> = alt_result
                                        .lock()
                                        .get_candidate_data()
                                        .iter()
                                        .map(|data| self.process_clause_candidate(data))
                                        .collect();
                                    if let Some((alt_index, alt_candidate)) =
                                        best_candidate(&alt_candidates)
                                    {
                                        let at = 1.min(inserted_candidates.len());
                                        inserted_candidates.insert(
                                            at,
                                            (at_ref(&alt_prevs, alt_index).clone(), alt_candidate),
                                        );
                                    }
                                }
                            }
                        }
                        if satisfied {
                            if let Some(key) = &resolved_conversion_cache_key
                                && inserted_candidates
                                    .iter()
                                    .all(|item| item.1.data.iter().all(|data| !is_user_word(data)))
                            {
                                zenzai_memoization_cache.cache_resolved_conversion(
                                    ZenzResolvedConversion {
                                        result_prevs: inserted_candidates
                                            .iter()
                                            .map(|item| item.0.clone())
                                            .collect(),
                                        result_lattice_head: resolved_lattice_head(&lattice),
                                        prefix_constraint: constraint.clone(),
                                        satisfying_candidate: candidate.clone(),
                                    },
                                    key.clone(),
                                );
                            }
                            break 'search make_cache(
                                &lattice,
                                lattice_is_complete,
                                constraint,
                                Some(candidate.clone()),
                                Some(candidate.clone()),
                            );
                        }
                        break 'search make_cache(
                            &lattice,
                            lattice_is_complete,
                            constraint,
                            None,
                            None,
                        );
                    }
                    NextAction::Continue => {
                        if !lattice_is_complete {
                            lattice = Lattice::new();
                            lattice_is_complete = true;
                        }
                        break 'review;
                    }
                    NextAction::Retry(candidate_index) => {
                        index = candidate_index;
                        // INFALLIBLE: `review` は `candidates` の添字だけを返す。
                        candidate = at_ref(&candidates, candidate_index).clone();
                    }
                }
            }
        };
        eos_node.lock().prevs = inserted_candidates
            .iter()
            .map(|item| item.0.clone())
            .collect();
        (eos_node, lattice, cache)
    }

    /// ローマ字の打ちかけが残る打鍵の結果（ADR-051）。モデルを呼ばず、前の打鍵の先頭の候補を制約にして
    /// 辞書の下書きを 1 回だけ作り、その最良の 1 件を結果にする。キャッシュは前の打鍵のままにする。
    ///
    /// 次の場合は `None` で、今までの経路（推論する）に戻す。
    /// - 打ちかけが残っていない。
    /// - 打ちかけを除いた読みが、前のキャッシュの読みと違う（「ん」「っ」が確定する打鍵、部分確定・削除の直後など）。
    ///   前のキャッシュのままでは、次のかな確定の打鍵が、かなを 1 字ずつ打った場合と同じにならない。
    /// - 制約を満たす下書きが無い。
    pub fn all_zenzai_for_pending_input(
        &mut self,
        input_data: &ComposingText,
        zenzai_cache: &ZenzaiCache,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Option<(LatticeNodeRef, Lattice, ZenzaiCache)> {
        let lattice_input_data = Self::zenzai_lattice_input_data(input_data);
        let input_style = lattice_input_data
            .input()
            .last()
            .map_or(InputStyle::Direct, |element| element.input_style.clone());
        let dropped_suffix_count = self
            .resolve_predictive_input_source(&lattice_input_data, &input_style)
            .dropped_suffix_count;
        if dropped_suffix_count == 0
            || !zenzai_cache.continues_with_pending_input(&lattice_input_data, dropped_suffix_count)
        {
            return None;
        }
        self.draft_for_pending_input(&lattice_input_data, zenzai_cache, dicdata_store_state)
    }

    /// 下書き `draft` の中で覚えた表記を選び直したもの（本家に無い。ADR-053）。変わらなければ `None`
    ///
    /// 制約は、制約つきの変換と同じ決まりで守る。モデルが覚えた語を断った後
    /// （`ignore_memory_and_user_dictionary`）は選び直さない。
    fn respelled_draft(
        &mut self,
        draft: &RegisteredNode,
        lattice: &Lattice,
        constraint: &PrefixConstraint,
    ) -> Option<(RegisteredNode, Candidate)> {
        if constraint.ignore_memory_and_user_dictionary {
            return None;
        }
        let node = self.dicdata_store.respell(draft, lattice, constraint)?;
        let candidate = self.process_clause_candidate(&node.get_candidate_data());
        Some((node, candidate))
    }

    fn draft_for_pending_input(
        &mut self,
        lattice_input_data: &ComposingText,
        zenzai_cache: &ZenzaiCache,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Option<(LatticeNodeRef, Lattice, ZenzaiCache)> {
        let constraint = zenzai_cache.get_display_constraint(lattice_input_data);
        let preprocessed_lattice =
            zenzai_cache.get_preprocessed_lattice(lattice_input_data, self, dicdata_store_state);
        let (draft_result, lattice) = if constraint.is_empty() {
            self.kana2lattice_all(
                lattice_input_data,
                1,
                false,
                preprocessed_lattice,
                dicdata_store_state,
            )
        } else {
            self.kana2lattice_all_with_prefix_constraint(
                lattice_input_data,
                1,
                &constraint,
                preprocessed_lattice,
                dicdata_store_state,
            )
        };
        let draft_prevs: Vec<RegisteredNode> = draft_result.lock().prevs.clone();
        let candidates: Vec<Candidate> = draft_result
            .lock()
            .get_candidate_data()
            .iter()
            .map(|data| self.process_clause_candidate(data))
            .collect();
        let (index, _) = best_candidate(&candidates)?;
        let draft = at_ref(&draft_prevs, index);
        let respelled = self.respelled_draft(draft, &lattice, &constraint);
        let eos_node = LatticeNode::eos_node();
        eos_node.lock().prevs = vec![respelled.map_or_else(|| draft.clone(), |(node, _)| node)];
        Some((eos_node, lattice, zenzai_cache.for_pending_input()))
    }

    /// `zenzaiLatticeInputData(for:)`
    #[must_use]
    pub fn zenzai_lattice_input_data(input_data: &ComposingText) -> ComposingText {
        if input_data.is_at_end_index() {
            input_data.clone()
        } else {
            input_data.prefix_to_cursor_position()
        }
    }

    /// `zenzaiInputCursorPosition(for:)`
    #[must_use]
    pub fn zenzai_input_cursor_position(input_data: &ComposingText) -> Option<isize> {
        if input_data.is_at_end_index() {
            None
        } else {
            Some(input_data.convert_target_cursor_position())
        }
    }

    fn review(
        candidate_index: usize,
        candidates: &[Candidate],
        review_result: CandidateEvaluationResult,
        constraint: &mut PrefixConstraint,
    ) -> NextAction {
        match review_result {
            CandidateEvaluationResult::Error => {
                // 何らかのエラーが発生
                swift_utils::debug!("error");
                NextAction::Return {
                    constraint: constraint.clone(),
                    alternative_constraints: Vec::new(),
                    satisfied: false,
                }
            }
            CandidateEvaluationResult::Pass {
                score,
                alternative_constraints,
            } => {
                // 合格
                swift_utils::debug!("passed:", score);
                NextAction::Return {
                    constraint: constraint.clone(),
                    alternative_constraints,
                    satisfied: true,
                }
            }
            CandidateEvaluationResult::FixRequired { prefix_constraint } => {
                let new_constraint = Self::normalized_zenz_constraint(
                    &prefix_constraint,
                    false,
                    constraint.ignore_memory_and_user_dictionary,
                    constraint.fixed_prefix,
                );
                Self::review_new_constraint(
                    candidate_index,
                    candidates,
                    constraint,
                    new_constraint,
                    "fixRequired",
                )
            }
            CandidateEvaluationResult::WholeResult(whole_constraint) => {
                let new_constraint = Self::normalized_zenz_constraint(
                    whole_constraint.as_bytes(),
                    true,
                    constraint.ignore_memory_and_user_dictionary,
                    constraint.fixed_prefix,
                );
                Self::review_new_constraint(
                    candidate_index,
                    candidates,
                    constraint,
                    new_constraint,
                    "wholeResult",
                )
            }
        }
    }

    /// `review` の `.fixRequired` と `.wholeResult` に共通の後半（元は同じ内容が 2 回書かれている）
    fn review_new_constraint(
        candidate_index: usize,
        candidates: &[Candidate],
        constraint: &mut PrefixConstraint,
        new_constraint: PrefixConstraint,
        kind: &str,
    ) -> NextAction {
        // 同じ制約が2回連続で出てきたら諦める
        if *constraint == new_constraint {
            if !constraint.ignore_memory_and_user_dictionary
                && at_ref(candidates, candidate_index)
                    .data
                    .iter()
                    .any(is_user_word)
            {
                // `ignoreMemoryAndUserDictionary`でない場合、学習候補がモデルにリジェクトされた可能性を検討する
                swift_utils::debug!(
                    "same constraint (",
                    kind,
                    "), but retry without memory and user dictionary:",
                    format!("{new_constraint:?}")
                );
                constraint.ignore_memory_and_user_dictionary = true;
                return Self::retry_candidate(candidate_index, candidates, &new_constraint)
                    .map_or(NextAction::Continue, NextAction::Retry);
            }
            // それ以外の場合で同じ制約が2回連続で出てきたら諦める
            swift_utils::debug!(
                "same constraint (",
                kind,
                "):",
                format!("{new_constraint:?}")
            );
            return NextAction::Return {
                constraint: PrefixConstraint::from_bytes(Vec::new()),
                alternative_constraints: Vec::new(),
                satisfied: false,
            };
        }
        // 制約が得られたので、更新する
        let is_incremental_update = new_constraint
            .constraint
            .starts_with(&constraint.constraint);
        *constraint = new_constraint.clone();
        swift_utils::debug!("update constraint:", format!("{constraint:?}"));
        if is_incremental_update {
            // もし制約を満たす候補があるならそれを使って再レビューチャレンジを戦うことで、推論を減らせる
            // この処理の正当性は、prefix constraintが漸進的に更新され、candidatesの構築時に可能な候補がすべて確認されたことに由来する
            // このため、学習候補などが最終ドラフトとして採択され、prefix constraintが漸進的更新になっていない場合（!isIncrementalUpdate）この処理は行わない
            if let Some(i) = Self::retry_candidate(candidate_index, candidates, &new_constraint) {
                return NextAction::Retry(i);
            }
        }
        NextAction::Continue
    }

    /// 断られた候補の代わりに見せる、制約を満たす候補。`candidates` は点の順に並んでいないので、
    /// 点の最も高いものを選ぶ（本家は並びの最初のもの。ADR-057）。同点は先のもの
    fn retry_candidate(
        candidate_index: usize,
        candidates: &[Candidate],
        constraint: &PrefixConstraint,
    ) -> Option<usize> {
        let mut best: Option<(usize, &Candidate)> = None;
        for (i, candidate) in candidates.iter().enumerate() {
            if i != candidate_index
                && Self::candidate_satisfies(candidate, constraint)
                && Self::heuristic_retry_validation(&candidate.text)
                && best.is_none_or(|(_, best)| best.value < candidate.value)
            {
                best = Some((i, candidate));
            }
        }
        let (i, candidate) = best?;
        swift_utils::debug!("found", candidate.text.clone(), "as another retry");
        Some(i)
    }

    /// `normalizedZenzConstraint(_:defaultHasEOS:ignoreMemoryAndUserDictionary:fixedPrefix:)`
    #[must_use]
    pub fn normalized_zenz_constraint(
        constraint_bytes: &[u8],
        default_has_eos: bool,
        ignore_memory_and_user_dictionary: bool,
        fixed_prefix: Option<FixedPrefix>,
    ) -> PrefixConstraint {
        // fixedPrefixの byte 数をそのまま引き継げるのは、ZenzCandidateEvaluator.evaluate が結果の先頭に固定された表記を戻すため
        if let Some(prefix) = Self::prefix_before_alignment_separator(constraint_bytes) {
            return PrefixConstraint::new(
                prefix,
                true,
                ignore_memory_and_user_dictionary,
                fixed_prefix,
            );
        }
        PrefixConstraint::new(
            constraint_bytes.to_vec(),
            default_has_eos,
            ignore_memory_and_user_dictionary,
            fixed_prefix,
        )
    }

    fn prefix_before_alignment_separator(bytes: &[u8]) -> Option<Vec<u8>> {
        let separator = ZenzPromptBuilder::ALIGNMENT_SEPARATOR.as_bytes();
        if bytes.len() < separator.len() {
            return None;
        }
        for index in 0..=(bytes.len() - separator.len()) {
            // INFALLIBLE: `index + separator.len() <= bytes.len()`。
            let window = unwrap_or_trap(bytes.get(index..index + separator.len()));
            if window == separator {
                return Some(unwrap_or_trap(bytes.get(..index)).to_vec());
            }
        }
        None
    }

    /// `candidate(_:satisfies:)`
    fn candidate_satisfies(candidate: &Candidate, constraint: &PrefixConstraint) -> bool {
        if constraint.has_eos {
            candidate.text.as_bytes() == constraint.constraint.as_slice()
        } else {
            candidate
                .text
                .as_bytes()
                .starts_with(&constraint.constraint)
        }
    }

    /// リトライの候補に対して恣意的なバリデーションを実施する
    fn heuristic_retry_validation(text: &str) -> bool {
        // 合成濁点・半濁点
        !text.chars().any(|c| c == '\u{3099}' || c == '\u{309A}')
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input_management::composing_text::ComposingCount;

    fn candidate(text: &str, value: f32) -> Candidate {
        Candidate::simple(text, value, ComposingCount::InputCount(1), 0, Vec::new())
    }

    /// 断られた候補の代わりは、並びの順によらず、制約を満たす中で点の最も高いもの（ADR-057）
    #[test]
    fn a_rejected_candidate_is_replaced_by_the_best_one() {
        let constraint = PrefixConstraint::new("塞".as_bytes().to_vec(), false, false, None);
        let mut candidates = vec![
            candidate("塞井で", -30.0),
            candidate("負債で", -5.0),
            candidate("塞いで", -12.0),
            candidate("塞いデ", -12.0),
            candidate("塞か\u{3099}で", -1.0),
        ];
        assert_eq!(
            Kana2Kanji::retry_candidate(1, &candidates, &constraint),
            Some(2)
        );
        assert_eq!(
            Kana2Kanji::retry_candidate(2, &candidates, &constraint),
            Some(3)
        );
        candidates.truncate(2);
        assert_eq!(
            Kana2Kanji::retry_candidate(0, &candidates, &constraint),
            None
        );
    }
}
