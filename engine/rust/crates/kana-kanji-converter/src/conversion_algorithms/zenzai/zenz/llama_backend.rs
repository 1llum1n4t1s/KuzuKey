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
//! - モデル: 上流の llama.cpp は fork 専用の pre-tokenizer（`gpt2-small-japanese-char`）を読めないので、
//!   読み込みに失敗したときだけ、語彙の扱いを fork と同じにするメタデータの上書きを付けて読み直す（`FORK_VOCAB_OVERRIDES`）。
//! - `n_seq_max`: 元は既定の 1 のまま sequence 1 も使う（評価用 0 と入力予測用 1）。ここでは 2 にする。
//!   KV は統一する（`kv_unified = true`）。分けると 1 系列の上限が `n_ctx / n_seq_max` = 256 になり、
//!   長い入力の推論が失敗する（元の 1 系列は 512。ADR-055）。
//! - batch の `n_seq_max` は 1（各トークンが属する sequence は 1 つ）。
//! - `llama_memory_seq_rm` の結果（部分除去の失敗）は元と同じく捨てる。
//! - flash attention は `llama_flash_attn_type` の `ENABLED`（元の `flash_attn = true` 相当）。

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

/// azooKey の fork の llama.cpp だけが知る pre-tokenizer 名（`tokenizer.ggml.pre`）。
const FORK_PRE_TOKENIZER: &str = "gpt2-small-japanese-char";

/// 上流の llama.cpp に fork の語彙の扱いを読み替えさせる、メタデータの上書き（キー、値）。
/// Zenz の GGUF は `tokenizer.ggml.pre = "gpt2-small-japanese-char"` で、fork の llama.cpp だけが読める。
///
/// fork（`ebfced6c5`）の差分は、`gpt2-small-japanese-char` を GPT-2 と同じ分割にすること、特殊トークンを
/// `unk = 0`・`pad = 1`・`bos = 2`・`eos = 3` に固定すること（GGUF の値は読まない）、空白と改行を `[UNK]` にすることの 3 つ。
/// 最後の 1 つは、エンジンが先に空白を U+3000 に、改行を空に置き換える（`preprocess_text`）ので表に出ない。
/// 上の読み替えで、fork の `llama-tokenize` と同じトークン列になる（zenz-v3-small の 270 行で確認済み。zenz-v3.5 の GGUF も同じ読み替えで読む）。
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
                // llama.cpp の文字列の上書きは 128 バイト（終端の NUL を含む）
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
        // `LlamaModel::load_from_file` は存在しないパスで debug_assert を落とす。元は NULL を返すだけ。
        if !Path::new(path).exists() {
            return None;
        }
        // まず元と同じに読む。fork 専用の pre-tokenizer の GGUF（Zenz）は上流では読めないので、
        // 失敗したときだけ、語彙の扱いを fork と同じに読み替えて読み直す。
        // 上流が後からこの pre-tokenizer を知って読めた場合も、特殊トークンの ID が fork と違う（GGUF は bos=1・eos=2）ので、読み替えて読み直す。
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
            // 元は CPU のデバイスが無ければ NULL（読み込み失敗）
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fork_vocab_overrides_can_be_passed_to_llama() {
        for (key, value) in FORK_VOCAB_OVERRIDES {
            assert!(CString::new(key).is_ok(), "{key}");
            assert!(value.value().is_some(), "{key}");
        }
    }

    /// 1 系列で `n_ctx` の半分を超える長さを推論できること。動かし方は下のテストと同じで、
    /// フィルターを `one_sequence` にする。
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

    /// 実モデルで確かめる。環境変数 `KUZUKEY_ZENZ_GGUF` に同梱モデル（zenz-v3.2-small）の GGUF を指定して、
    /// `engine/rust` で `cargo test -p kana-kanji-converter --features zenzai-cpu --lib fork_only -- --ignored`。
    /// 期待値は、fork（azooKey/llama.cpp `10131b2`）の `llama-tokenize --ids --no-bos` の出力。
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
