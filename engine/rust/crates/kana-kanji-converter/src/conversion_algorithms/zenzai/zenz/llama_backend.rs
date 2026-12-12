//! feature `zenzai`: `llama-cpp-2`（llama.cpp）で動かす `NeuralRuntime` の実装。
//!
//! 元の `Sources/CZenzBackend/backend.c`（`azk_neural_api_v1`）の写し。設定は元と同じ:
//! - モデル: `use_mmap = true`。`cpu_only` なら CPU のデバイスだけ・`n_gpu_layers = 0`・`split_mode = NONE`。
//! - context: `n_ctx = 512`・`n_batch = 512`・`n_ubatch = 64`・`n_threads = n_threads_batch = threads`・`no_perf = true`・
//!   `offload_kqv = !cpu_only`・`flash_attn = true`。
//! - batch: 512 トークン分。`decode` はトークン数が 0 以下か 512 超なら失敗。各トークンに位置・sequence を付け、
//!   `i >= logits_start` のトークンだけロジットを出力する。
//! - `tokenize` は `llama_tokenize(..., parse_special = false)`、`token_piece` は `lstrip = 0`・`special = false`。
//!
//! 元との意図した違い（報告対象）:
//! - `n_seq_max`: 元は既定の 1 のまま sequence 1 も使う（評価用 0 と入力予測用 1）。ここでは 2 にする。
//! - batch の `n_seq_max` は 1（各トークンが属する sequence は 1 つ）。
//! - `llama_memory_seq_rm` の結果（部分除去の失敗）は元と同じく捨てる。
//! - flash attention は `llama_flash_attn_type` の `ENABLED`（元の `flash_attn = true` 相当）。

use std::num::NonZeroU32;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::model::params::{LlamaModelParams, LlamaSplitMode};
use llama_cpp_2::token::LlamaToken;
use llama_cpp_2::{LlamaBackendDeviceType, list_llama_ggml_backend_devices};

use super::NeuralRuntimeModel;

/// 1 回の `decode` に載せられるトークン数（元の `llama_batch_init(512, 0, 1)`）
const BATCH_CAPACITY: usize = 512;

/// llama.cpp の backend はプロセスで 1 回だけ初期化できる。
fn llama_backend() -> Option<&'static LlamaBackend> {
    static BACKEND: OnceLock<Option<LlamaBackend>> = OnceLock::new();
    BACKEND.get_or_init(|| LlamaBackend::init().ok()).as_ref()
}

/// モデルの実体
pub struct Model {
    model: LlamaModel,
}

impl Model {
    pub fn load(path: &str, cpu_only: bool) -> Option<Self> {
        let backend = llama_backend()?;
        // `LlamaModel::load_from_file` は存在しないパスで debug_assert を落とす。元は NULL を返すだけ。
        if !Path::new(path).exists() {
            return None;
        }
        let mut params = LlamaModelParams::default().with_use_mmap(true);
        if cpu_only {
            params = params
                .with_n_gpu_layers(0)
                .with_split_mode(LlamaSplitMode::None);
            // 元は CPU のデバイスが無ければ NULL（読み込み失敗）
            let cpu = list_llama_ggml_backend_devices()
                .into_iter()
                .find(|device| device.device_type == LlamaBackendDeviceType::Cpu)?;
            params = params.with_devices(&[cpu.index]).ok()?;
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
    /// モデル（所有者）を借りる context。モデルより先に解放される。
    struct ContextCell {
        owner: Arc<NeuralRuntimeModel>,
        #[not_covariant]
        dependent: LlamaContext,
    }
);

/// native context の実体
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

    /// `decode` の後、`logits_start` 以降の各トークンの出力行を連結して返す。失敗は `None`。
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
        // 元は戻り値のない `llama_memory_seq_cp`
        let _ = self.cell.with_dependent_mut(|_, context| {
            context.kv_cache_seq_cp(source, destination, Some(0), Some(end))
        });
    }

    pub fn sequence_position(&self, sequence: i32) -> i32 {
        self.cell
            .with_dependent(|_, context| context.kv_cache_seq_pos_max(sequence))
    }
}
