//! `ConversionAlgorithms/Core/FullInputProcessingWithPrefixConstraint.swift`

use super::super::kana2kanji::Kana2Kanji;
use super::super::lattice::{DualIndex, Lattice, LatticeDualIndexMap};
use super::super::lattice_node::{LatticeNode, LatticeNodeRef};
use super::super::registered_node::RegisteredNode;
use super::super::trap::{at_ref, to_index};
use super::super::zenzai::PrefixConstraint;
use crate::PValue;
use crate::dictionary_management::dicdata_store::IndexRange;
use crate::dictionary_management::dicdata_store_state::DicdataStoreState;
use crate::dictionary_management::entry::DicdataElementMetadata;
use crate::input_management::ComposingText;

/// `[.isLearned, .isFromUserDictionary]`
const LEARNED_OR_USER_DICTIONARY: u32 = DicdataElementMetadata::IS_LEARNED.raw_value()
    | DicdataElementMetadata::IS_FROM_USER_DICTIONARY.raw_value();

/// `metadata.isDisjoint(with: [.isLearned, .isFromUserDictionary])`
fn is_static_dictionary(metadata: DicdataElementMetadata) -> bool {
    metadata.raw_value() & LEARNED_OR_USER_DICTIONARY == 0
}

/// `computeMatchedAndTotalLength(prev:currentWord:constraintBytes:)`:
/// 制約と一致したバイト数と、`prev` の鎖 + 現在の語の候補の全バイト数
fn compute_matched_and_total_length(
    prev: Option<&RegisteredNode>,
    current_word: &str,
    constraint_bytes: &[u8],
) -> (usize, usize) {
    let previous_total = prev.map_or(0, |node| usize::from(node.candidate_utf8_count()));
    let mut matched = prev.map_or(0, |node| usize::from(node.constraint_matched_utf8_count()));
    let total = previous_total + current_word.len();

    // 直前までに不一致がなければ、今回追加する単語だけを照合する。
    // RegisteredNode生成時に累積値を保持するため、経路全体の再走査は不要。
    if matched != previous_total.min(constraint_bytes.len()) {
        return (matched, total);
    }
    for &byte in current_word.as_bytes() {
        if matched >= constraint_bytes.len() || byte != *at_ref(constraint_bytes, matched) {
            break;
        }
        matched += 1;
    }
    (matched, total)
}

/// `matchesFixedPrefix(matched:total:fixedByteCount:)`: 固定された表記は、学習データやユーザ辞書由来のノードにも制約として掛ける。
/// 経路の表記が固定された byte 数に達するまで、制約と一致していることを求める。
fn matches_fixed_prefix(matched: usize, total: usize, fixed_byte_count: usize) -> bool {
    matched >= total.min(fixed_byte_count)
}

/// `extendMatched(matched:nextWord:constraintBytes:)`: 現在の一致位置から次の語を照合する
fn extend_matched(matched: usize, next_word: &str, constraint_bytes: &[u8]) -> (usize, bool) {
    let mut ci = matched;
    if ci >= constraint_bytes.len() {
        return (ci, false);
    }
    for &b in next_word.as_bytes() {
        if ci >= constraint_bytes.len() {
            return (ci, false);
        }
        if b != *at_ref(constraint_bytes, ci) {
            return (ci, true);
        }
        ci += 1;
    }
    (ci, false)
}

impl Kana2Kanji {
    /// カナを漢字に変換する関数, 前提はなくかな列が与えられた場合（接頭辞制約つき）。
    pub fn kana2lattice_all_with_prefix_constraint(
        &mut self,
        input_data: &ComposingText,
        n_best: usize,
        constraint: &PrefixConstraint,
        preprocessed_lattice: Option<Lattice>,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> (LatticeNodeRef, Lattice) {
        let result = LatticeNode::eos_node();
        let input_count = input_data.input().len();
        let surface_count = swift_utils::characters(input_data.convert_target()).len();
        let index_map = LatticeDualIndexMap::new(input_data);
        let lattice_indices = index_map.indices(input_count, surface_count);
        let lattice = if let Some(preprocessed_lattice) = preprocessed_lattice {
            preprocessed_lattice
        } else {
            let mut raw_nodes: Vec<Vec<LatticeNode>> = Vec::with_capacity(lattice_indices.len());
            for &index in &lattice_indices {
                raw_nodes.push(self.lookup_dicdata_for_index(
                    input_data,
                    index,
                    false,
                    dicdata_store_state,
                ));
            }
            Lattice::with_raw_nodes(input_count, surface_count, raw_nodes)
        };
        let constraint_bytes: &[u8] = &constraint.constraint;
        let constraint_length = constraint_bytes.len();
        let fixed_byte_count = constraint.fixed_prefix.map_or(0, |fixed| fixed.byte_count);
        let enforces_constraint_on_static_dictionary =
            !constraint.ignore_memory_and_user_dictionary;
        // 「i文字目から始まるnodes」に対して
        for (is_head, node_array) in lattice.indexed_nodes(&lattice_indices) {
            // それぞれのnodeに対して
            for node in &node_array {
                let mut node_guard = node.lock();
                if node_guard.prevs.is_empty() {
                    continue;
                }
                if n_best == 1
                    && let Some(previous) = node_guard.prevs.first().cloned()
                {
                    let w_value: PValue = node_guard.data.value();
                    let value: PValue = previous.total_value()
                        + w_value
                        + (if is_head {
                            self.dicdata_store
                                .get_cc_value(previous.data().rcid, node_guard.data.lcid)
                        } else {
                            0.0
                        });
                    let next_index = index_map.dual_index(node_guard.range.end_index());
                    let match_state = compute_matched_and_total_length(
                        Some(&previous),
                        &node_guard.data.word,
                        constraint_bytes,
                    );
                    if next_index.surface_index() == Some(surface_count) {
                        if enforces_constraint_on_static_dictionary
                            && is_static_dictionary(node_guard.data.metadata)
                        {
                            let condition = if constraint.has_eos {
                                match_state.0 == constraint_length
                                    && match_state.1 == constraint_length
                            } else {
                                match_state.0 == constraint_length
                            };
                            if !condition {
                                continue;
                            }
                        } else if !matches_fixed_prefix(
                            match_state.0,
                            match_state.1,
                            fixed_byte_count,
                        ) {
                            continue;
                        }
                        let value = value
                            + self
                                .dicdata_store
                                .get_input_end_value(&node_guard.data, node_guard.range);
                        let new_node = node_guard.get_registered_node(0, value, Some(match_state));
                        let mut result_guard = result.lock();
                        match result_guard.prevs.first_mut() {
                            Some(current) if new_node.total_value() > current.total_value() => {
                                *current = new_node;
                            }
                            Some(_) => {}
                            None => result_guard.prevs.push(new_node),
                        }
                        continue;
                    }

                    let cc_latter = self.dicdata_store.get_cc_latter(node_guard.data.rcid);
                    let next_nodes = lattice.at(next_index);
                    // 後続が無ければ、写し元を作らない
                    if next_nodes.iter().next().is_none() {
                        continue;
                    }
                    let registered = node_guard.get_registered_node(0, 0.0, Some(match_state));
                    let left_words = registered.left_words();
                    for next_node in &next_nodes {
                        let mut next_guard = next_node.lock();
                        let new_value = value
                            + cc_latter.get(to_index(next_guard.data.lcid))
                            + self
                                .dicdata_store
                                .get_neighbor_value(node_guard.role(), next_guard.role())
                            + self
                                .dicdata_store
                                .get_affinity_value(&left_words, next_guard.role())
                            + self
                                .dicdata_store
                                .get_far_value(&left_words, next_guard.homophone());
                        if let Some(current) = next_guard.prevs.first()
                            && current.total_value() >= new_value
                        {
                            continue;
                        }
                        if enforces_constraint_on_static_dictionary
                            && is_static_dictionary(next_guard.data.metadata)
                        {
                            if match_state.0 != match_state.1.min(constraint_length) {
                                continue;
                            }
                            let next_length = next_guard.data.word.len();
                            let (matched, mismatch) = extend_matched(
                                match_state.0,
                                &next_guard.data.word,
                                constraint_bytes,
                            );
                            if mismatch {
                                continue;
                            }
                            let new_total = match_state.1 + next_length;
                            let is_compatible = if constraint.has_eos {
                                matched == new_total && new_total < constraint_length
                            } else {
                                matched == constraint_length
                                    || (new_total <= constraint_length && matched == new_total)
                            };
                            if !is_compatible {
                                continue;
                            }
                        } else {
                            let (matched, _) = extend_matched(
                                match_state.0,
                                &next_guard.data.word,
                                constraint_bytes,
                            );
                            let new_total = match_state.1 + next_guard.data.word.len();
                            if !matches_fixed_prefix(matched, new_total, fixed_byte_count) {
                                continue;
                            }
                        }
                        let new_node = registered.with_total_value(new_value);
                        if let Some(slot) = next_guard.prevs.first_mut() {
                            *slot = new_node;
                        } else {
                            next_guard.prevs.push(new_node);
                        }
                    }
                    continue;
                }
                // 生起確率を取得する。
                let w_value: PValue = node_guard.data.value();
                let lcid = node_guard.data.lcid;
                // valuesを更新する
                let values: Vec<PValue> = if is_head {
                    node_guard
                        .prevs
                        .iter()
                        .map(|prev| {
                            prev.total_value()
                                + w_value
                                + self.dicdata_store.get_cc_value(prev.data().rcid, lcid)
                        })
                        .collect()
                } else {
                    node_guard
                        .prevs
                        .iter()
                        .map(|prev| prev.total_value() + w_value)
                        .collect()
                };
                node_guard.values = values;
                // 変換した文字数
                let next_index = index_map.dual_index(node_guard.range.end_index());
                // 文字数がcountと等しい場合登録する
                if next_index.surface_index() == Some(surface_count) {
                    // Precompute matched/total lengths per prev for (prev + current word)
                    let mt_per_prev: Vec<(usize, usize)> = node_guard
                        .prevs
                        .iter()
                        .map(|prev| {
                            compute_matched_and_total_length(
                                Some(prev),
                                &node_guard.data.word,
                                constraint_bytes,
                            )
                        })
                        .collect();
                    let eos_value = self
                        .dicdata_store
                        .get_input_end_value(&node_guard.data, node_guard.range);
                    for index in 0..node_guard.prevs.len() {
                        let (matched, total) = *at_ref(&mt_per_prev, index);
                        // 学習データやユーザ辞書由来の場合は素通しする
                        if enforces_constraint_on_static_dictionary
                            && is_static_dictionary(node_guard.data.metadata)
                        {
                            // 最終チェック（EOS時の条件に合わせる）
                            let condition = if constraint.has_eos {
                                matched == constraint_length && total == constraint_length
                            } else {
                                matched == constraint_length
                            };
                            if !condition {
                                continue;
                            }
                        } else if !matches_fixed_prefix(matched, total, fixed_byte_count) {
                            continue;
                        }
                        let value = *at_ref(&node_guard.values, index) + eos_value;
                        let newnode = node_guard.get_registered_node(
                            index,
                            value,
                            Some(*at_ref(&mt_per_prev, index)),
                        );
                        let mut result_guard = result.lock();
                        if n_best == 1 {
                            match result_guard.prevs.first_mut() {
                                Some(current) if newnode.total_value() > current.total_value() => {
                                    *current = newnode;
                                }
                                Some(_) => {}
                                None => result_guard.prevs.push(newnode),
                            }
                        } else {
                            result_guard.prevs.push(newnode);
                        }
                    }
                } else {
                    let next_nodes = lattice.at(next_index);
                    // 後続が無ければ、写し元を作らない
                    if next_nodes.iter().next().is_none() {
                        continue;
                    }
                    // Precompute matched/total lengths per prev for (prev + current word)
                    let mt_per_prev: Vec<(usize, usize)> = node_guard
                        .prevs
                        .iter()
                        .map(|prev| {
                            compute_matched_and_total_length(
                                Some(prev),
                                &node_guard.data.word,
                                constraint_bytes,
                            )
                        })
                        .collect();
                    let cc_latter = self.dicdata_store.get_cc_latter(node_guard.data.rcid);
                    let node_values: Vec<PValue> = node_guard.values.clone();
                    // prev ごとの経路は先に 1 回だけ作り、挿入するときは得点だけを替える
                    let registered: Vec<RegisteredNode> = mt_per_prev
                        .iter()
                        .enumerate()
                        .map(|(index, &state)| {
                            node_guard.get_registered_node(index, 0.0, Some(state))
                        })
                        .collect();
                    // nodeの繋がる次にあり得る全てのnextnodeに対して
                    for nextnode in &next_nodes {
                        let mut next_guard = nextnode.lock();
                        // クラスの連続確率を計算する。
                        let cc_value: PValue = cc_latter.get(to_index(next_guard.data.lcid))
                            + self
                                .dicdata_store
                                .get_neighbor_value(node_guard.role(), next_guard.role());
                        // nodeの持っている全てのprevnodeに対して
                        for (index, &value) in node_values.iter().enumerate() {
                            let template = at_ref(&registered, index);
                            let left = &template.left_words();
                            let mut new_value: PValue = cc_value
                                + value
                                + self
                                    .dicdata_store
                                    .get_affinity_value(left, next_guard.role());
                            // 離れた語の得点は減点だけなので、足す前から入らないものは引かない
                            if next_guard
                                .prevs
                                .get(n_best.wrapping_sub(1))
                                .is_none_or(|prev| prev.total_value() < new_value)
                            {
                                new_value += self
                                    .dicdata_store
                                    .get_far_value(left, next_guard.homophone());
                            }
                            // 追加すべきindexを取得する
                            let lastindex: usize = next_guard
                                .prevs
                                .iter()
                                .rposition(|prev| prev.total_value() >= new_value)
                                .map_or(0, |position| position + 1);
                            if lastindex == n_best {
                                continue;
                            }
                            // 制約チェックは重いので、必要なものに対してのみ行う
                            // common prefixが単語か制約のどちらかに一致している必要
                            // 制約 AB 単語 ABC (OK)
                            // 制約 AB 単語 A   (OK)
                            // 制約 AB 単語 AC  (NG)
                            // ただし、学習データやユーザ辞書由来の場合は素通しする
                            let (matched_prev, total_prev) = *at_ref(&mt_per_prev, index);
                            if enforces_constraint_on_static_dictionary
                                && is_static_dictionary(next_guard.data.metadata)
                            {
                                // ensure no prior mismatch
                                if matched_prev != total_prev.min(constraint_length) {
                                    continue;
                                }
                                let next_len = next_guard.data.word.len();
                                // matchedPrevまではconstraintBytesと一致しているので、その先をチェックする
                                let (matched_ext, mismatch) = extend_matched(
                                    matched_prev,
                                    &next_guard.data.word,
                                    constraint_bytes,
                                );
                                if mismatch {
                                    continue;
                                }
                                let new_total = total_prev + next_len;
                                let ok = if constraint.has_eos {
                                    // require strict prefix of constraint
                                    matched_ext == new_total && new_total < constraint_length
                                } else {
                                    // accept either: constraint is prefix of candidate, or candidate is prefix of constraint
                                    matched_ext == constraint_length
                                        || (new_total <= constraint_length
                                            && matched_ext == new_total)
                                };
                                if !ok {
                                    continue;
                                }
                            } else {
                                let (matched_ext, _) = extend_matched(
                                    matched_prev,
                                    &next_guard.data.word,
                                    constraint_bytes,
                                );
                                let new_total = total_prev + next_guard.data.word.len();
                                if !matches_fixed_prefix(matched_ext, new_total, fixed_byte_count) {
                                    continue;
                                }
                            }
                            // カウントがオーバーしている場合は除去する
                            if next_guard.prevs.len() >= n_best {
                                next_guard.prevs.pop();
                            }
                            let newnode = template.with_total_value(new_value);
                            // removeしてからinsertした方が速い (insertはO(N)なので)
                            next_guard.prevs.insert(lastindex, newnode);
                        }
                    }
                }
            }
        }
        (result, lattice)
    }

    /// `buildLatticeWithIncrementalCache(inputData:inputCount:surfaceCount:incrementalCacheInfo:dicdataStoreState:)`:
    /// 逐次入力の差分更新を活用してLatticeを構築
    pub fn build_lattice_with_incremental_cache(
        &mut self,
        input_data: &ComposingText,
        input_count: usize,
        surface_count: usize,
        incremental_cache_info: Option<(&ComposingText, &Lattice)>,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Lattice {
        let index_map = LatticeDualIndexMap::new(input_data);
        let lattice_indices = index_map.indices(input_count, surface_count);
        let Some((cached_input_data, cached_lattice)) = incremental_cache_info else {
            // キャッシュがない場合は通常の辞書引き
            return self.lookup_all(
                input_data,
                &lattice_indices,
                input_count,
                surface_count,
                dicdata_store_state,
            );
        };

        // 差分を計算
        let old_input = cached_input_data.input();
        let new_input = input_data.input();
        let old_surface = swift_utils::characters(cached_input_data.convert_target());
        let new_surface = swift_utils::characters(input_data.convert_target());

        // 共通プレフィックスを計算
        let common_input_count = old_input
            .iter()
            .zip(new_input)
            .take_while(|(old, new)| old == new)
            .count();
        let common_surface_count = old_surface
            .iter()
            .zip(&new_surface)
            .take_while(|(old, new)| old == new)
            .count();

        // inputの中間が変更された場合は通常の処理に戻す。
        // Roman/AZIKの逐次入力では、inputは単純なsuffix追加でも
        // convertTargetの未確定suffixが `k -> か` のように書き換わる。
        // そのケースは下で独立セグメント境界まで戻し、suffixだけ作り直す。
        if common_input_count != old_input.len() {
            return self.lookup_all(
                input_data,
                &lattice_indices,
                input_count,
                surface_count,
                dicdata_store_state,
            );
        }

        // 逐次入力の場合：既存Latticeから共通部分を再利用し、新しい部分のみ辞書引き

        // surfaceの末尾書き換えがある場合、commonSurfaceCountがローマ字変換の
        // 独立セグメント内を指すことがある。その位置ではinput/surfaceの
        // 対応が一意でないため、直前の独立セグメント境界まで戻す。
        let reusable_boundary: (usize, usize) = if common_surface_count == old_surface.len() {
            (common_input_count, common_surface_count)
        } else {
            // `max { surface が同じなら input の小さい方が前、そうでなければ surface の小さい方が前 }`
            // （(surface, input) の辞書順の最大。input は重複しないので辞書の列挙順に依らない）
            cached_input_data
                .input_index_to_surface_index_map()
                .into_iter()
                .filter(|&(_, surface)| surface <= common_surface_count)
                .max_by_key(|&(input, surface)| (surface, input))
                .unwrap_or((0, 0))
        };
        let reusable_input_count = reusable_boundary.0;
        let reusable_surface_count = reusable_boundary.1;

        // 純粋なsuffix追加では既存Latticeの全ノードがそのまま有効なので、
        // 各ノード配列のfilterと再構築を避ける。削除を伴う場合だけprefixを切り出す。
        let mut new_lattice = if reusable_input_count == old_input.len()
            && reusable_surface_count == old_surface.len()
        {
            cached_lattice.clone()
        } else {
            cached_lattice.prefix(reusable_input_count, reusable_surface_count)
        };
        new_lattice.reset_node_states();

        // 新規部分に関わる辞書引き（既存部分から新規部分にまたがる単語も含む）
        // lookupDicdata自体がmaxlengthより長い範囲を探索しないため、それより前から
        // 始まるノードは新規suffixへ到達できない。
        let earliest_affected_input_index =
            (reusable_input_count + 1).saturating_sub(self.dicdata_store.maxlength);
        let earliest_affected_surface_index =
            (reusable_surface_count + 1).saturating_sub(self.dicdata_store.maxlength);
        let mut additional_raw_nodes: Vec<Vec<LatticeNode>> =
            Vec::with_capacity(lattice_indices.len());
        for &index in &lattice_indices {
            let input_range: Option<IndexRange> = match index.input_index() {
                Some(i_index)
                    if i_index >= earliest_affected_input_index
                        && reusable_input_count.max(i_index) < input_count =>
                {
                    Some((
                        i_index,
                        Some(reusable_input_count.max(i_index)..input_count),
                    ))
                }
                _ => None,
            };
            let surface_range: Option<IndexRange> = match index.surface_index() {
                Some(s_index)
                    if s_index >= earliest_affected_surface_index
                        && reusable_surface_count.max(s_index) < surface_count =>
                {
                    Some((
                        s_index,
                        Some(reusable_surface_count.max(s_index)..surface_count),
                    ))
                }
                _ => None,
            };

            // 新規部分に関わる場合のみ辞書引き
            if input_range.is_some() || surface_range.is_some() {
                additional_raw_nodes.push(self.dicdata_store.lookup_dicdata(
                    input_data,
                    input_range.as_ref(),
                    surface_range.as_ref(),
                    false,
                    dicdata_store_state,
                ));
            } else {
                // 完全に既存部分のみの場合は空配列
                additional_raw_nodes.push(Vec::new());
            }
        }

        // 追加部分をマージ
        let additional_lattice =
            Lattice::with_raw_nodes(input_count, surface_count, additional_raw_nodes);

        new_lattice.merge(&additional_lattice);
        new_lattice
    }

    /// 全位置を辞書引きして `Lattice` にする（`buildLatticeWithIncrementalCache` の通常の辞書引きの部分）
    fn lookup_all(
        &mut self,
        input_data: &ComposingText,
        lattice_indices: &[DualIndex],
        input_count: usize,
        surface_count: usize,
        dicdata_store_state: &mut DicdataStoreState,
    ) -> Lattice {
        let mut raw_nodes: Vec<Vec<LatticeNode>> = Vec::with_capacity(lattice_indices.len());
        for &index in lattice_indices {
            raw_nodes.push(self.lookup_dicdata_for_index(
                input_data,
                index,
                false,
                dicdata_store_state,
            ));
        }
        Lattice::with_raw_nodes(input_count, surface_count, raw_nodes)
    }
}
