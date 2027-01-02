use std::sync::Arc;

use super::zenz_context::ZenzError;

#[cfg(feature = "zenzai")]
#[path = "llama_backend.rs"]
mod backend;

#[cfg(not(feature = "zenzai"))]
mod backend {

    pub enum Model {}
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

pub type NeuralToken = i32;

pub struct NeuralRuntimeModel {
    inner: backend::Model,
}

impl NeuralRuntimeModel {
    const CPU_ONLY: bool = cfg!(feature = "zenzai-cpu");

    pub fn new(path: &str) -> Result<Self, ZenzError> {
        match backend::Model::load(path, Self::CPU_ONLY) {
            Some(inner) => Ok(Self { inner }),
            None => Err(ZenzError::CouldNotLoadModel {
                path: path.to_string(),
            }),
        }
    }

    #[must_use]
    pub fn vocabulary_size(&self) -> usize {
        self.inner.vocab_size()
    }

    #[must_use]
    pub fn bos(&self) -> NeuralToken {
        self.inner.bos()
    }

    #[must_use]
    pub fn eos(&self) -> NeuralToken {
        self.inner.eos()
    }

    #[must_use]
    pub fn tokenize(&self, text: &str, add_bos: bool) -> Option<Vec<NeuralToken>> {
        self.inner.tokenize(text, add_bos)
    }

    #[must_use]
    pub fn token_piece(&self, token: NeuralToken) -> Vec<u8> {
        self.inner.token_piece(token)
    }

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

pub struct NeuralRuntimeContext {
    _model: Arc<NeuralRuntimeModel>,
    inner: backend::Context,
}

impl NeuralRuntimeContext {
    pub fn decode(
        &mut self,
        tokens: &[NeuralToken],
        position: usize,
        sequence: i32,
        logits_start: usize,
    ) -> Option<Vec<f32>> {
        self.inner.decode(tokens, position, sequence, logits_start)
    }

    pub fn remove_sequence(&mut self, sequence: i32, start: i32) -> bool {
        self.inner.remove_sequence(sequence, start)
    }

    pub fn copy_sequence(&mut self, source: i32, destination: i32, end: i32) {
        self.inner.copy_sequence(source, destination, end);
    }

    #[must_use]
    pub fn sequence_position(&self, sequence: i32) -> i32 {
        self.inner.sequence_position(sequence)
    }
}
