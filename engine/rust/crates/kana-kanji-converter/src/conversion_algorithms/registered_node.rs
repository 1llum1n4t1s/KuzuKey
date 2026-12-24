//! `ConversionAlgorithms/RegisteredNode.swift`

use std::sync::Arc;

use super::lattice::LatticeRange;
use super::trap::at_ref;
use crate::PValue;
use crate::converter_api::{Candidate, CandidateData, ClauseDataUnit};
use crate::dictionary_management::affinity::{LeftWords, carry};
use crate::dictionary_management::dicdata_store::DicdataStore;
use crate::dictionary_management::entry::{CIDData, DicdataElement, DicdataElementMetadata};

/// `UInt16(clamping:)`
fn clamp_u16(value: usize) -> u16 {
    u16::try_from(value).unwrap_or(u16::MAX)
}

/// `RegisteredNodePayload`: N-bestの複数経路で共通する辞書データと入力範囲を1回だけ保持する。
#[derive(Debug)]
pub struct RegisteredNodePayload {
    pub data: DicdataElement,
    pub range: LatticeRange,
}

impl RegisteredNodePayload {
    /// `init(data:range:)`
    #[must_use]
    pub fn new(data: DicdataElement, range: LatticeRange) -> Self {
        Self { data, range }
    }
}

/// `RegisteredNode`（元は `indirect enum`）。
///
/// 辞書データと入力範囲は、同じ `LatticeNode` から派生した N-best 経路間で共有する。
/// `clone` は `prev` の鎖を共有する（元のボックスの共有と同じ）。
#[derive(Clone, Debug)]
pub struct RegisteredNode {
    payload: Arc<RegisteredNodePayload>,
    prev: Option<Arc<RegisteredNode>>,
    total_value: PValue,
    candidate_utf8_count: u16,
    constraint_matched_utf8_count: u16,
    /// 次の単語との相性を見るための、左の内容語
    left_words: LeftWords,
}

impl RegisteredNode {
    /// `init(data:registered:totalValue:range:)`
    #[must_use]
    pub fn new(
        data: DicdataElement,
        registered: Option<RegisteredNode>,
        total_value: PValue,
        range: LatticeRange,
    ) -> Self {
        let candidate_utf8_count = registered
            .as_ref()
            .map_or(0, |node| usize::from(node.candidate_utf8_count))
            + data.word.len();
        let left_words = carry(
            registered
                .as_ref()
                .map_or(LeftWords::EMPTY, |node| node.left_words),
            &data,
        );
        Self {
            left_words,
            payload: Arc::new(RegisteredNodePayload::new(data, range)),
            prev: registered.map(Arc::new),
            total_value,
            candidate_utf8_count: clamp_u16(candidate_utf8_count),
            constraint_matched_utf8_count: 0,
        }
    }

    /// `init(payload:registered:totalValue:constraintState:)`。`constraint_state` は `(matched, total)`。
    #[must_use]
    pub fn with_payload(
        payload: Arc<RegisteredNodePayload>,
        registered: Option<RegisteredNode>,
        total_value: PValue,
        constraint_state: Option<(usize, usize)>,
    ) -> Self {
        let candidate_utf8_count = constraint_state.map_or_else(
            || {
                registered
                    .as_ref()
                    .map_or(0, |node| usize::from(node.candidate_utf8_count))
                    + payload.data.word.len()
            },
            |(_, total)| total,
        );
        let left_words = carry(
            registered
                .as_ref()
                .map_or(LeftWords::EMPTY, |node| node.left_words),
            &payload.data,
        );
        Self {
            left_words,
            payload,
            prev: registered.map(Arc::new),
            total_value,
            candidate_utf8_count: clamp_u16(candidate_utf8_count),
            constraint_matched_utf8_count: clamp_u16(
                constraint_state.map_or(0, |(matched, _)| matched),
            ),
        }
    }

    /// 得点だけを替えた写し。辞書データと `prev` の鎖は共有する。
    #[must_use]
    pub fn with_total_value(&self, total_value: PValue) -> Self {
        Self {
            total_value,
            ..self.clone()
        }
    }

    /// `data`: このノードが保持する辞書データ
    #[must_use]
    pub fn data(&self) -> &DicdataElement {
        &self.payload.data
    }

    /// 次の単語から見た、左の内容語
    #[must_use]
    pub fn left_words(&self) -> LeftWords {
        self.left_words
    }

    /// `prev`: 1つ前のノードのデータ
    #[must_use]
    pub fn prev(&self) -> Option<&RegisteredNode> {
        self.prev.as_deref()
    }

    /// `totalValue`: 始点からこのノードまでのコスト
    #[must_use]
    pub fn total_value(&self) -> PValue {
        self.total_value
    }

    /// `candidateUTF8Count`
    #[must_use]
    pub fn candidate_utf8_count(&self) -> u16 {
        self.candidate_utf8_count
    }

    /// `constraintMatchedUTF8Count`
    #[must_use]
    pub fn constraint_matched_utf8_count(&self) -> u16 {
        self.constraint_matched_utf8_count
    }

    /// `range`: `composingText`の`input`で対応する範囲
    #[must_use]
    pub fn range(&self) -> LatticeRange {
        self.payload.range
    }

    /// `static func BOSNode()`: 始点ノードを生成する関数
    #[must_use]
    pub fn bos_node() -> Self {
        Self::new(DicdataElement::bos_data(), None, 0.0, LatticeRange::zero())
    }

    /// 確定した文の続きを変換するときの始点ノード（ADR-038）。`value` は、文頭から始めるときとの点数の差
    #[must_use]
    pub fn after_left(value: PValue, left_words: LeftWords) -> Self {
        Self {
            total_value: value,
            left_words,
            ..Self::bos_node()
        }
    }

    /// `static func fromLastCandidate(_:)`: 入力中、確定した部分を考慮した始点ノードを生成する関数
    #[must_use]
    pub fn from_last_candidate(candidate: &Candidate) -> Self {
        Self::new(
            DicdataElement::new(
                "",
                "",
                CIDData::Bos.cid(),
                candidate
                    .data
                    .last()
                    .map_or(CIDData::Bos.cid(), |element| element.rcid),
                candidate.last_mid,
                0.0,
                0.0,
                DicdataElementMetadata::EMPTY,
            ),
            None,
            0.0,
            LatticeRange::zero(),
        )
    }

    /// `getCandidateData()`: ノードを遡り、`CandidateData`を構築する関数。
    /// 文節単位の区切り情報を持った変換候補データを返す。
    #[must_use]
    pub fn get_candidate_data(&self) -> CandidateData {
        // 再帰を避けて、prevを起点まで辿ってから前方向に一度だけ処理する
        // 1) チェーンを収集（BOSまで）する
        let mut chain: Vec<&RegisteredNode> = Vec::with_capacity(8);
        let mut non_empty_count: usize = 0;
        let mut cursor: Option<&RegisteredNode> = Some(self);
        while let Some(node) = cursor {
            chain.push(node);
            if !node.data().word.is_empty() {
                non_empty_count += 1;
            }
            cursor = node.prev();
        }
        // 逆順にして起点->現在の順番にする
        chain.reverse();

        // 3) ローカル配列で構築して最後にCandidateDataへ格納
        let head = *at_ref(&chain, 0);
        let mut clauses: Vec<(ClauseDataUnit, PValue)> = Vec::with_capacity(non_empty_count + 1);
        let mut data: Vec<DicdataElement> = Vec::with_capacity(non_empty_count);
        let mut unit = ClauseDataUnit::new();
        unit.mid = head.data().mid;
        unit.ranges = vec![head.range()];
        // 作業中の最後の文節と、その文節の値。文節が確定する（境界）か、最後に1回だけ `clauses` へ入れる。
        let mut last_clause = unit;
        let mut last_value: PValue = 0.0;

        // 4) 前方向に一度だけ処理
        for i in 1..chain.len() {
            let node = *at_ref(&chain, i);
            // もとの実装と同じく、空語はスキップ
            if node.data().word.is_empty() {
                continue;
            }

            let prev_node = *at_ref(&chain, i - 1);
            if last_clause.text.is_empty()
                || !DicdataStore::is_clause(prev_node.data().rcid, node.data().lcid)
            {
                // 文節継続
                last_clause.text.push_str(&node.data().word);
                last_clause.ranges.push(node.range());
                if (last_clause.mid == 500 && node.data().mid != 500)
                    || DicdataStore::include_mm_value_calculation(node.data())
                {
                    last_clause.mid = node.data().mid;
                }
                data.push(node.data().clone());
                last_clause.data_end_index = data.len() as isize - 1;
                last_value = node.total_value();
            } else {
                // 文節境界
                let mut new_unit = ClauseDataUnit::new();
                new_unit.text.clone_from(&node.data().word);
                new_unit.ranges.push(node.range());
                if DicdataStore::include_mm_value_calculation(node.data()) {
                    new_unit.mid = node.data().mid;
                }
                last_clause.next_lcid = node.data().lcid;
                data.push(node.data().clone());
                new_unit.data_end_index = data.len() as isize - 1;
                clauses.push((std::mem::replace(&mut last_clause, new_unit), last_value));
                last_value = node.total_value();
            }
        }
        clauses.push((last_clause, last_value));
        CandidateData {
            left_words: head.left_words(),
            ..CandidateData::new(clauses, data)
        }
    }
}
