//! `ConversionAlgorithms/LatticeNode.swift`

use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

use swift_utils::character_count;

use super::lattice::LatticeRange;
use super::registered_node::{RegisteredNode, RegisteredNodePayload};
use super::trap::at_ref;
use crate::PValue;
use crate::converter_api::CandidateData;
use crate::dictionary_management::affinity::{Role, homophone, role};
use crate::dictionary_management::entry::DicdataElement;

/// ラティスのノード。これを用いて計算する。
///
/// 元は `final class`。共有して書き換えるときは [`LatticeNodeRef`] を使う。
#[derive(Clone, Debug)]
pub struct LatticeNode {
    /// このノードが保持する辞書データ
    pub data: DicdataElement,
    /// このノードの前に来ているノード。`N_best`の分だけ保存する
    pub prevs: Vec<RegisteredNode>,
    /// `prevs`の各要素に対応するスコアのデータ
    pub values: Vec<PValue>,
    /// inputData.input内のrange
    ///
    /// 元は `didSet` で `registeredNodePayload` を消す。Rust は `get_registered_node` が、キャッシュした
    /// payload の `range` と現在の `range` を比べて、違えば作り直す（結果は同じ）。
    pub range: LatticeRange,
    /// 1 度だけのカタカナの覚えた語（ADR-040）。点数を書き換える前に判定したもので、書き換えた後の点数
    /// からは回数を逆算できないので、ノードに持つ。語の等価やハッシュには入れない
    pub(crate) one_off_katakana: bool,
    /// 左の文をまたぐ、覚えた語の後ろの部分。`IS_LEARNED` は持たせない（読み全体の加点と選び直しの対象に
    /// しないため）が、覚えた語と同じく点数では捨てない
    pub(crate) from_learned: bool,
    registered_node_payload: Option<Arc<RegisteredNodePayload>>,
    /// `data.word` の書記素数。`data` は構築後に変わらないので、ペナルティ計算のために1回だけ数える。
    word_count: usize,
    role: Role,
    homophone: u32,
}

impl LatticeNode {
    /// `init(data:range:)`
    #[must_use]
    pub fn new(data: DicdataElement, range: LatticeRange) -> Self {
        let values = vec![data.value()];
        let word_count = character_count(&data.word);
        Self {
            word_count,
            role: role(&data.word, data.lcid),
            homophone: homophone(&data),
            data,
            prevs: Vec::new(),
            values,
            range,
            one_off_katakana: false,
            from_learned: false,
            registered_node_payload: None,
        }
    }

    /// `data.word` の書記素数（構築時に数えた値）
    #[must_use]
    pub fn word_count(&self) -> usize {
        self.word_count
    }

    /// 相性の計算での役割
    #[must_use]
    pub fn role(&self) -> Role {
        self.role
    }

    /// 離れた内容語との相性を見るための鍵（`affinity::homophone`）
    #[must_use]
    pub fn homophone(&self) -> u32 {
        self.homophone
    }

    /// `static var EOSNode`: `EOS`に対応するノード。
    #[must_use]
    pub fn eos_node() -> LatticeNodeRef {
        LatticeNodeRef::new(Self::new(DicdataElement::eos_data(), LatticeRange::zero()))
    }

    /// `getRegisteredNode(_:value:constraintState:)`
    ///
    /// `LatticeNode`の持っている情報を反映した`RegisteredNode`を作成する。
    /// `LatticeNode`は複数の過去のノードを持つことができるが、`RegisteredNode`は1つしか持たない。
    /// `constraint_state` は `(matched, total)`。
    pub fn get_registered_node(
        &mut self,
        index: usize,
        value: PValue,
        constraint_state: Option<(usize, usize)>,
    ) -> RegisteredNode {
        let payload = match &self.registered_node_payload {
            Some(payload) if payload.range == self.range => Arc::clone(payload),
            _ => {
                let payload = Arc::new(RegisteredNodePayload::new(self.data.clone(), self.range));
                self.registered_node_payload = Some(Arc::clone(&payload));
                payload
            }
        };
        RegisteredNode::with_payload(
            payload,
            Some(at_ref(&self.prevs, index).clone()),
            value,
            constraint_state,
        )
    }

    /// `getCandidateData()`: 再帰的にノードを遡り、`CandidateData`を構築する関数。
    /// 最終的に`EOS`ノードにおいて実行する想定のAPI。
    #[must_use]
    pub fn get_candidate_data(&self) -> Vec<CandidateData> {
        self.prevs
            .iter()
            .map(RegisteredNode::get_candidate_data)
            .collect()
    }
}

/// `LatticeNode`（class）への共有ハンドル。`clone` は同じノードを指す。
///
/// 中身は `Arc<Mutex<_>>`（`Send` にするため）。元のクラスと同じく、同時に二重に借りることはしない。
/// 二重に借りた（再入した）ときは停止する。
#[derive(Clone, Debug)]
pub struct LatticeNodeRef(Arc<Mutex<LatticeNode>>);

impl LatticeNodeRef {
    /// ノードを共有ハンドルにする。
    #[must_use]
    pub fn new(node: LatticeNode) -> Self {
        Self(Arc::new(Mutex::new(node)))
    }

    /// ノードを借りる（読み書き）。
    #[expect(
        clippy::panic,
        reason = "INFALLIBLE: 元のクラスは再入しない。再入は実装の誤りなので止める"
    )]
    pub fn lock(&self) -> MutexGuard<'_, LatticeNode> {
        match self.0.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => panic!("LatticeNode is already borrowed"),
        }
    }

    /// 同じノードを指しているか（`===`）。
    #[must_use]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
