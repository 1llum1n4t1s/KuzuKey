//! 推論。言い方ごとの固定部は一度だけ読み、その時点の状態を保存して、要求のたびに戻して使い回す。
//!
//! context に置く sequence は 1 本だけにする（固定部を別の sequence に置いて複製すると、ほかの sequence が
//! あることで logits がずれる）。
//! 戻した状態から読んだ結果は、同じ位置で分けて読んだ結果と一致する。

use std::num::NonZeroU32;
use std::path::Path;

use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::context::session::{LlamaStateSeqFlags, SeqState};
use llama_cpp_2::context::LlamaContext;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::token::LlamaToken;

use crate::prompt::{self, Style};

const CONTEXT: u32 = 4096;
const BATCH: usize = 512;
const THREADS: i32 = 4;
const SEQUENCE: i32 = 0;
/// 案の長さの上限（トークン）。
const MAX_OUTPUT: usize = 512;

pub struct Generator {
    model: &'static LlamaModel,
    context: LlamaContext<'static>,
    batch: LlamaBatch<'static>,
    /// 固定部を読んだ後の状態と、固定部の長さ（言い方ごと）
    fixed: [Option<(SeqState, usize)>; Style::COUNT],
}

fn text_of(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl Generator {
    /// モデルを読む。モデルはプロセスの終わりまで手放さない（メモリはプロセスを終えて返す）。
    ///
    /// # Errors
    /// モデルを読めないとき。
    pub fn load(path: &Path) -> Result<Self, String> {
        let mut backend = LlamaBackend::init().map_err(text_of)?;
        backend.void_logs();
        let backend: &'static LlamaBackend = Box::leak(Box::new(backend));
        let parameters = LlamaModelParams::default()
            .with_use_mmap(true)
            .with_n_gpu_layers(0);
        let model = LlamaModel::load_from_file(backend, path, &parameters).map_err(text_of)?;
        let model: &'static LlamaModel = Box::leak(Box::new(model));
        let parameters = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(CONTEXT))
            .with_n_batch(BATCH as u32)
            .with_n_seq_max(1)
            .with_n_threads(THREADS)
            .with_n_threads_batch(THREADS);
        let context = model.new_context(backend, parameters).map_err(text_of)?;
        Ok(Self {
            model,
            context,
            batch: LlamaBatch::new(BATCH, 1),
            fixed: Default::default(),
        })
    }

    /// `tokens` を `start` の位置から読む。`logits` なら最後のトークンの確率を残す。
    /// `cancelled` が true を返したら、途中でやめて false。
    fn decode(
        &mut self,
        tokens: &[LlamaToken],
        start: usize,
        logits: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        for (chunk_index, chunk) in tokens.chunks(BATCH).enumerate() {
            if cancelled() {
                return Ok(false);
            }
            self.batch.clear();
            for (index, token) in chunk.iter().enumerate() {
                let at = chunk_index * BATCH + index;
                self.batch
                    .add(
                        *token,
                        (start + at) as i32,
                        &[SEQUENCE],
                        logits && at + 1 == tokens.len(),
                    )
                    .map_err(text_of)?;
            }
            self.context.decode(&mut self.batch).map_err(text_of)?;
        }
        Ok(true)
    }

    /// context を固定部を読んだ直後の状態にして、固定部の長さを返す。取り消されたら `None`。
    fn prepare(
        &mut self,
        style: Style,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<usize>, String> {
        let slot = style as usize;
        self.context.clear_kv_cache();
        if let Some((state, length)) = &self.fixed[slot] {
            self.context
                .state_seq_set(state, SEQUENCE)
                .map_err(text_of)?;
            return Ok(Some(*length));
        }
        let tokens = self
            .model
            .vocab()
            .tokenize(prompt::fixed(style).as_bytes(), false, true);
        if !self.decode(&tokens, 0, false, cancelled)? {
            return Ok(None);
        }
        let state = self
            .context
            .state_seq_get(SEQUENCE, LlamaStateSeqFlags::empty())
            .map_err(text_of)?;
        self.fixed[slot] = Some((state, tokens.len()));
        Ok(Some(tokens.len()))
    }

    /// `text` の案のトークン列。取り消されたときと、上限までに終わらなかったときは `None`。
    ///
    /// # Errors
    /// 推論に失敗したとき。
    pub fn generate(
        &mut self,
        style: Style,
        text: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Vec<LlamaToken>>, String> {
        let Some(fixed) = self.prepare(style, cancelled)? else {
            return Ok(None);
        };
        let vocab = self.model.vocab();
        let limit = (vocab.tokenize(text.as_bytes(), false, false).len() * 3 + 48).min(MAX_OUTPUT);
        // 利用者の文章は、制御トークンとして読まない
        let mut tail = Vec::new();
        for piece in prompt::pieces(&prompt::user(style, text)) {
            tail.extend(vocab.tokenize(piece.as_bytes(), false, false));
        }
        tail.extend(vocab.tokenize(prompt::REPLY.as_bytes(), false, true));
        if !self.decode(&tail, fixed, true, cancelled)? {
            return Ok(None);
        }
        let mut position = fixed + tail.len();
        let mut index = (tail.len() - 1) % BATCH;
        let mut output = Vec::new();
        while output.len() < limit {
            let best = self
                .context
                .get_logits_ith(index as i32)
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(token, _)| LlamaToken::new(token as i32))
                .ok_or("no logits")?;
            if vocab.is_eog(best) {
                return Ok(Some(output));
            }
            output.push(best);
            if !self.decode(&[best], position, true, cancelled)? {
                return Ok(None);
            }
            position += 1;
            index = 0;
        }
        Ok(None)
    }

    /// トークン列の文章。
    pub fn text(&self, tokens: &[LlamaToken]) -> String {
        let vocab = self.model.vocab();
        let bytes: Vec<u8> = tokens
            .iter()
            .flat_map(|&token| vocab.token_to_piece(token, false, None))
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}
