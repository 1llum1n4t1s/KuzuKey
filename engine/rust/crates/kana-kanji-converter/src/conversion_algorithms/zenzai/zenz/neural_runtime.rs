//! `Zenz/NeuralRuntime.swift`
//!
//! 元の Swift は C の関数表（`azk_neural_api_v1`）経由で llama.cpp を呼ぶ。Windows の元ビルドは Zenzai のトレイトなしで、
//! `azk_linked_neural_backend_v1()` が NULL を返すので、モデルを一切読めない（`couldNotLoadModel`）。
//!
//! - 既定のビルド（feature `zenzai` なし）: 元の Windows ビルドと同じ空の実装。`NeuralRuntimeModel::new` は常に失敗する。
//! - feature `zenzai`: `llama-cpp-2` で llama.cpp を呼ぶ実装（`llama_backend.rs`）。
//!
//! 元との意図した違い:
//! - ロジットは生ポインターではなく、`decode` が返す持ち主つきの `Vec<f32>`（最後の `decode` の出力行だけ）。
//! - `tokenPiece` は 8 バイトの緩衝で試し、足りなければ取り直す元の流儀をやめ、全体のバイト列を返す。

use std::sync::Arc;

use super::zenz_context::ZenzError;

#[cfg(feature = "zenzai")]
#[path = "llama_backend.rs"]
mod backend;

#[cfg(not(feature = "zenzai"))]
mod backend {
    //! 空の実装（元の Windows ビルドの `azk_linked_neural_backend_v1() == NULL` と同じ）。値を作れない型だけを持つ。

    /// モデルの実体（作れない）
    pub enum Model {}
    /// native context の実体（作れない）
    pub enum Context {}

    impl Model {
        pub fn load(_path: &str, _cpu_only: bool) -> Option<Self> {
            None
        }

        pub fn vocab_size(&self) -> usize {
            match *self {}
        }

        pub fn bos(&self) -> i32 {
            match *self {}
        }

        pub fn eos(&self) -> i32 {
            match *self {}
        }

        pub fn tokenize(&self, _text: &str, _add_bos: bool) -> Option<Vec<i32>> {
            match *self {}
        }

        pub fn token_piece(&self, _token: i32) -> Vec<u8> {
            match *self {}
        }
    }

    impl Context {
        pub fn create(
            _model: &std::sync::Arc<super::NeuralRuntimeModel>,
            _threads: i32,
            _cpu_only: bool,
        ) -> Option<Self> {
            None
        }

        pub fn decode(
            &mut self,
            _tokens: &[i32],
            _position: usize,
            _sequence: i32,
            _logits_start: usize,
        ) -> Option<Vec<f32>> {
            match *self {}
        }

        pub fn remove_sequence(&mut self, _sequence: i32, _start: i32) -> bool {
            match *self {}
        }

        pub fn copy_sequence(&mut self, _source: i32, _destination: i32, _end: i32) {
            match *self {}
        }

        pub fn sequence_position(&self, _sequence: i32) -> i32 {
            match *self {}
        }
    }
}

/// `typealias NeuralToken = Int32`
pub type NeuralToken = i32;

/// `NeuralRuntimeModel`
pub struct NeuralRuntimeModel {
    inner: backend::Model,
}

impl NeuralRuntimeModel {
    /// 元は `ZenzaiCPU` トレイトのときだけ `true`。ここでは feature `zenzai-cpu`。
    const CPU_ONLY: bool = cfg!(feature = "zenzai-cpu");

    /// `init(path:)`
    ///
    /// # Errors
    /// モデルを読めないとき（既定のビルドでは常に）。
    pub fn new(path: &str) -> Result<Self, ZenzError> {
        match backend::Model::load(path, Self::CPU_ONLY) {
            Some(inner) => Ok(Self { inner }),
            None => Err(ZenzError::CouldNotLoadModel {
                path: path.to_string(),
            }),
        }
    }

    /// `vocabularySize`
    #[must_use]
    pub fn vocabulary_size(&self) -> usize {
        self.inner.vocab_size()
    }

    /// `bos`
    #[must_use]
    pub fn bos(&self) -> NeuralToken {
        self.inner.bos()
    }

    /// `eos`
    #[must_use]
    pub fn eos(&self) -> NeuralToken {
        self.inner.eos()
    }

    /// `tokenize(_:byteCount:into:capacity:addBOS:)`。`llama_tokenize`（`parse_special = false`）。
    /// 失敗（元の戻り値が負）は `None`。
    #[must_use]
    pub fn tokenize(&self, text: &str, add_bos: bool) -> Option<Vec<NeuralToken>> {
        self.inner.tokenize(text, add_bos)
    }

    /// `tokenPiece(_:into:capacity:)`（`lstrip = 0`、`special = false`）。終端の NUL を含まない全体のバイト列。
    #[must_use]
    pub fn token_piece(&self, token: NeuralToken) -> Vec<u8> {
        self.inner.token_piece(token)
    }

    /// `makeContext(threads:)`
    ///
    /// # Errors
    /// context を作れないとき。
    pub fn make_context(self: &Arc<Self>, threads: i32) -> Result<NeuralRuntimeContext, ZenzError> {
        match backend::Context::create(self, threads, Self::CPU_ONLY) {
            Some(inner) => Ok(NeuralRuntimeContext {
                _model: Arc::clone(self),
                inner,
            }),
            None => Err(ZenzError::CouldNotLoadContext),
        }
    }
}

/// `NeuralRuntimeContext`
pub struct NeuralRuntimeContext {
    /// モデルより先に解放しない
    _model: Arc<NeuralRuntimeModel>,
    inner: backend::Context,
}

impl NeuralRuntimeContext {
    /// `decode(_:position:sequence:logitsStart:)` と、続く `logits` の読み出しをまとめたもの。
    ///
    /// 成功なら、`logits_start` 以降の各トークンの出力行（`語彙数 × (トークン数 - logits_start)` 個、先頭が `logits_start` 番目）。
    /// 失敗（元は戻り値が 0 でない）は `None`。
    pub fn decode(
        &mut self,
        tokens: &[NeuralToken],
        position: usize,
        sequence: i32,
        logits_start: usize,
    ) -> Option<Vec<f32>> {
        self.inner.decode(tokens, position, sequence, logits_start)
    }

    /// `removeSequence(_:from:)`（`end` は常に -1 = 最後まで）
    pub fn remove_sequence(&mut self, sequence: i32, start: i32) -> bool {
        self.inner.remove_sequence(sequence, start)
    }

    /// `copySequence(from:to:end:)`（開始は常に 0）
    pub fn copy_sequence(&mut self, source: i32, destination: i32, end: i32) {
        self.inner.copy_sequence(source, destination, end);
    }

    /// `sequencePosition(_:)`
    #[must_use]
    pub fn sequence_position(&self, sequence: i32) -> i32 {
        self.inner.sequence_position(sequence)
    }
}
