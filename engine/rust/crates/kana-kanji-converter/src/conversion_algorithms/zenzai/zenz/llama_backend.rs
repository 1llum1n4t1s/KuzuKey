use std::ffi::CString;
use std::num::NonZeroU32;
use std::os::raw::c_char;
use std::path::Path;
use std::pin::pin;
use std::sync::{Arc, OnceLock};

use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::model::params::kv_overrides::ParamOverrideValue;
use llama_cpp_2::model::params::{LlamaModelParams, LlamaSplitMode};
use llama_cpp_2::token::LlamaToken;
use llama_cpp_2::{LlamaBackendDeviceType, list_llama_ggml_backend_devices};

use super::NeuralRuntimeModel;

const BATCH_CAPACITY: usize = 512;

fn llama_backend() -> Option<&'static LlamaBackend> {
    static BACKEND: OnceLock<Option<LlamaBackend>> = OnceLock::new();
    BACKEND.get_or_init(|| LlamaBackend::init().ok()).as_ref()
}

pub struct Model {
    model: LlamaModel,
}

const FORK_PRE_TOKENIZER: &str = "gpt2-small-japanese-char";

const FORK_VOCAB_OVERRIDES: [(&str, VocabOverride); 5] = [
    ("tokenizer.ggml.pre", VocabOverride::Str("gpt-2")),
    ("tokenizer.ggml.unknown_token_id", VocabOverride::Int(0)),
    ("tokenizer.ggml.padding_token_id", VocabOverride::Int(1)),
    ("tokenizer.ggml.bos_token_id", VocabOverride::Int(2)),
    ("tokenizer.ggml.eos_token_id", VocabOverride::Int(3)),
];

#[derive(Clone, Copy)]
enum VocabOverride {
    Str(&'static str),
    Int(i64),
}

impl VocabOverride {
    fn value(self) -> Option<ParamOverrideValue> {
        match self {
            Self::Int(value) => Some(ParamOverrideValue::Int(value)),
            Self::Str(text) => {
                let mut buffer = [0 as c_char; 128];
                if text.len() >= buffer.len() {
                    return None;
                }
                for (slot, byte) in buffer.iter_mut().zip(text.bytes()) {
                    *slot = byte as c_char;
                }
                Some(ParamOverrideValue::Str(buffer))
            }
        }
    }
}

impl Model {
    pub fn load(path: &str, cpu_only: bool) -> Option<Self> {
        let backend = llama_backend()?;
        if !Path::new(path).exists() {
            return None;
        }
        match Self::load_with(backend, path, cpu_only, false) {
            Some(model) if !model.has_fork_pre_tokenizer() => Some(model),
            _ => Self::load_with(backend, path, cpu_only, true),
        }
    }

    fn has_fork_pre_tokenizer(&self) -> bool {
        self.model
            .meta_val_str("tokenizer.ggml.pre")
            .is_ok_and(|pre| pre == FORK_PRE_TOKENIZER)
    }

    fn load_with(
        backend: &LlamaBackend,
        path: &str,
        cpu_only: bool,
        fork_vocab: bool,
    ) -> Option<Self> {
        let mut params = LlamaModelParams::default().with_use_mmap(true);
        if cpu_only {
            params = params
                .with_n_gpu_layers(0)
                .with_split_mode(LlamaSplitMode::None);
            let cpu = list_llama_ggml_backend_devices()
                .into_iter()
                .find(|device| device.device_type == LlamaBackendDeviceType::Cpu)?;
            params = params.with_devices(&[cpu.index]).ok()?;
        }
        let mut params = pin!(params);
        if fork_vocab {
            for (key, value) in FORK_VOCAB_OVERRIDES {
                let key = CString::new(key).ok()?;
                params.as_mut().append_kv_override(&key, value.value()?);
            }
        }
        let model = LlamaModel::load_from_file(backend, path, &params).ok()?;
        Some(Self { model })
    }

    pub fn vocab_size(&self) -> usize {
        usize::try_from(self.model.n_vocab()).unwrap_or(0)
    }

    pub fn bos(&self) -> i32 {
        self.model.vocab().bos().0
    }

    pub fn eos(&self) -> i32 {
        self.model.vocab().eos().0
    }

    pub fn tokenize(&self, text: &str, add_bos: bool) -> Option<Vec<i32>> {
        let tokens = self.model.vocab().tokenize(text.as_bytes(), add_bos, false);
        Some(tokens.into_iter().map(|token| token.0).collect())
    }

    pub fn token_piece(&self, token: i32) -> Vec<u8> {
        self.model
            .vocab()
            .token_to_piece(LlamaToken::new(token), false, None)
    }
}

self_cell::self_cell!(
    struct ContextCell {
        owner: Arc<NeuralRuntimeModel>,
        #[not_covariant]
        dependent: LlamaContext,
    }
);

pub struct Context {
    cell: ContextCell,
    batch: LlamaBatch<'static>,
}

impl Context {
    pub fn create(model: &Arc<NeuralRuntimeModel>, threads: i32, cpu_only: bool) -> Option<Self> {
        let backend = llama_backend()?;
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(512))
            .with_n_batch(512)
            .with_n_ubatch(64)
            .with_n_seq_max(2)
            .with_kv_unified(true)
            .with_n_threads(threads)
            .with_n_threads_batch(threads)
            .with_no_perf(true)
            .with_offload_kqv(!cpu_only)
            .with_flash_attention_policy(llama_cpp_sys_2::LLAMA_FLASH_ATTN_TYPE_ENABLED);
        let cell = ContextCell::try_new(Arc::clone(model), |owner| {
            owner.inner.model.new_context(backend, params)
        })
        .ok()?;
        Some(Self {
            cell,
            batch: LlamaBatch::new(BATCH_CAPACITY, 1),
        })
    }

    pub fn decode(
        &mut self,
        tokens: &[i32],
        position: usize,
        sequence: i32,
        logits_start: usize,
    ) -> Option<Vec<f32>> {
        let count = tokens.len();
        if count == 0 || count > BATCH_CAPACITY {
            return None;
        }
        self.batch.clear();
        for (index, token) in tokens.iter().enumerate() {
            let pos = i32::try_from(position.checked_add(index)?).ok()?;
            self.batch
                .add(
                    LlamaToken::new(*token),
                    pos,
                    &[sequence],
                    index >= logits_start,
                )
                .ok()?;
        }
        let batch = &mut self.batch;
        self.cell
            .with_dependent_mut(|_, context| context.decode(batch))
            .ok()?;
        let mut logits = Vec::new();
        self.cell.with_dependent(|_, context| {
            for index in logits_start..count {
                let Ok(batch_index) = i32::try_from(index) else {
                    break;
                };
                logits.extend_from_slice(context.get_logits_ith(batch_index));
            }
        });
        Some(logits)
    }

    pub fn remove_sequence(&mut self, sequence: i32, start: i32) -> bool {
        let Ok(start) = u32::try_from(start) else {
            return false;
        };
        self.cell
            .with_dependent_mut(|_, context| context.kv_cache_seq_rm(sequence, Some(start), None))
            .is_ok()
    }

    pub fn copy_sequence(&mut self, source: i32, destination: i32, end: i32) {
        let Ok(end) = u32::try_from(end) else {
            return;
        };
        let _ = self.cell.with_dependent_mut(|_, context| {
            context.kv_cache_seq_cp(source, destination, Some(0), Some(end))
        });
    }

    pub fn sequence_position(&self, sequence: i32) -> i32 {
        self.cell
            .with_dependent(|_, context| context.kv_cache_seq_pos_max(sequence))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Zenzai のモデルが要る"]
    fn one_sequence_can_use_more_than_half_of_the_context() {
        let path = std::env::var("KUZUKEY_ZENZ_GGUF").expect("KUZUKEY_ZENZ_GGUF");
        let model = Arc::new(NeuralRuntimeModel::new(&path).expect("モデルを読めない"));
        let mut context = Context::create(&model, 4, true).expect("context を作れない");
        for count in [257, 500] {
            assert!(context.remove_sequence(0, 0));
            let tokens = vec![243; count];
            assert!(
                context.decode(&tokens, 0, 0, count - 1).is_some(),
                "{count}"
            );
        }
    }

    #[test]
    #[ignore = "Zenzai のモデルが要る"]
    fn loads_fork_only_pre_tokenizer_with_the_forks_vocab() {
        let path = std::env::var("KUZUKEY_ZENZ_GGUF").expect("KUZUKEY_ZENZ_GGUF");
        let model = Model::load(&path, true);
        assert!(model.is_some(), "モデルを読めない: {path}");
        let Some(model) = model else { return };
        assert_eq!((model.bos(), model.eos(), model.vocab_size()), (2, 3, 6000));
        assert_eq!(
            model.tokenize("にほんごにゅうりょく", false),
            Some(vec![243, 583, 285, 398, 243, 1716, 266, 265, 499, 272])
        );
        assert_eq!(
            model.tokenize("東京都\u{3000}渋谷区", false),
            Some(vec![622, 738, 797, 567, 1949, 1285, 809])
        );
    }
}
