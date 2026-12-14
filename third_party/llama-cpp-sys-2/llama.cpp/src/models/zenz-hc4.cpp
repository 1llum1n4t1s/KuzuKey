// KuzuKey: zenz-hc4 (zenz-v3.5: HC4 の 4 本の残差ストリーム、Engram、Top-1 MoE)。
// azooKey/llama.cpp の PR 1 (1d50055985c521dde0d784f042b8fbc5fcd6958e, MIT) にある、
// 融合演算を使わない経路を今の構造へ移したもの。新しい ggml の演算は足さない。
#include "models.h"

#include "llama-impl.h"
#include "llama-kv-cache.h"

#include <array>
#include <stdexcept>

void llama_model_zenz_hc4::load_arch_hparams(llama_model_loader & ml) {
    ml.get_key(LLM_KV_ATTENTION_LAYERNORM_RMS_EPS, hparams.f_norm_rms_eps);

    if (hparams.n_expert != 0 && hparams.n_expert_used(0) != 1) {
        throw std::runtime_error("zenz-hc4 requires Top-1 routing");
    }
    // graph の assert はプロセスごと落とすので、壊れたモデルは読み込みで断る。
    if (hparams.n_embd_head_k() != hparams.n_embd_head_v()) {
        throw std::runtime_error("zenz-hc4 requires equal key and value head sizes");
    }

    type = LLM_TYPE_UNKNOWN;
}

void llama_model_zenz_hc4::load_arch_tensors(llama_model_loader & ml) {
    LLAMA_LOAD_LOCALS;

    // GGUF は結合済みと分割の両方の重みを持つ。使わないほうは数だけ合わせる。
    const int skip = TENSOR_NOT_REQUIRED | TENSOR_SKIP;

    tok_embd    = create_tensor(tn(LLM_TENSOR_TOKEN_EMBD,  "weight"), {n_embd, n_vocab}, 0);
    output_norm = create_tensor(tn(LLM_TENSOR_OUTPUT_NORM, "weight"), {n_embd}, 0);
    output      = create_tensor(tn(LLM_TENSOR_OUTPUT,      "weight"), {n_embd, n_vocab}, TENSOR_NOT_REQUIRED);
    if (output == NULL) {
        output = create_tensor(tn(LLM_TENSOR_TOKEN_EMBD, "weight"), {n_embd, n_vocab}, TENSOR_DUPLICATED);
    }

    extra.assign(n_layer, {});
    // Engram のマスクは表ごとに 1 つなので、層をまたいで行数がそろっていること。
    int64_t table_rows[3] = { 0, 0, 0 };

    for (int i = 0; i < n_layer; ++i) {
        auto & layer = layers[i];
        auto & ex    = extra[i];

        layer.attn_norm = create_tensor(tn(LLM_TENSOR_ATTN_NORM, "weight", i), {n_embd}, 0);

        create_tensor_qkv(layer, i, n_embd, n_embd_head_k * n_head, n_embd_k_gqa, n_embd_v_gqa, 0);
        if (layer.wqkv) {
            create_tensor(tn(LLM_TENSOR_ATTN_Q, "weight", i), {n_embd, n_embd_head_k * n_head}, skip);
            create_tensor(tn(LLM_TENSOR_ATTN_K, "weight", i), {n_embd, n_embd_k_gqa}, skip);
            create_tensor(tn(LLM_TENSOR_ATTN_V, "weight", i), {n_embd, n_embd_v_gqa}, skip);
        }

        layer.wo       = create_tensor(tn(LLM_TENSOR_ATTN_OUT, "weight", i), {n_embd_head_k * n_head, n_embd}, 0);
        layer.ffn_norm = create_tensor(tn(LLM_TENSOR_FFN_NORM, "weight", i), {n_embd}, 0);

        ex.attn_router   = create_tensor(tn(LLM_TENSOR_HC_ATTN_ROUTER, "weight", i), {4 * n_embd, 8}, 0);
        ex.attn_router_b = create_tensor(tn(LLM_TENSOR_HC_ATTN_ROUTER, "bias",   i), {8}, 0);
        ex.ffn_router    = create_tensor(tn(LLM_TENSOR_HC_FFN_ROUTER,  "weight", i), {4 * n_embd, 8}, 0);
        ex.ffn_router_b  = create_tensor(tn(LLM_TENSOR_HC_FFN_ROUTER,  "bias",   i), {8}, 0);

        if (ml.get_tensor_meta(tn(LLM_TENSOR_ENGRAM_TABLE2, "weight", i).str().c_str())) {
            const llm_tensor names[3] = {
                LLM_TENSOR_ENGRAM_TABLE2, LLM_TENSOR_ENGRAM_TABLE3, LLM_TENSOR_ENGRAM_TABLE4,
            };
            const int64_t widths[3] = { 32, 16, 16 };
            for (int order = 0; order < 3; ++order) {
                const auto name = tn(names[order], "weight", i);
                const auto * meta = ml.get_tensor_meta(name.str().c_str());
                // 行の番号はハッシュ値の下位ビットで作るので、行数は 2 の冪に限る。
                if (meta == nullptr || meta->ne[1] <= 0 || (meta->ne[1] & (meta->ne[1] - 1)) != 0) {
                    throw std::runtime_error("zenz-hc4: invalid engram table");
                }
                if (table_rows[order] != 0 && table_rows[order] != meta->ne[1]) {
                    throw std::runtime_error("zenz-hc4: engram tables differ between layers");
                }
                table_rows[order] = meta->ne[1];
                ex.engram_tables[order] = create_tensor(name, {widths[order], meta->ne[1]}, 0);
            }
            ex.engram_query = create_tensor(tn(LLM_TENSOR_ENGRAM_QUERY, "weight", i), {n_embd, 32}, 0);
            ex.engram_key   = create_tensor(tn(LLM_TENSOR_ENGRAM_KEY,   "weight", i), {64, 32}, 0);
            ex.engram_value = create_tensor(tn(LLM_TENSOR_ENGRAM_VALUE, "weight", i), {64, n_embd}, 0);
        }

        if (ml.get_tensor_meta(tn(LLM_TENSOR_FFN_GATE_INP, "weight", i).str().c_str())) {
            layer.ffn_gate_inp  = create_tensor(tn(LLM_TENSOR_FFN_GATE_INP,  "weight", i), {n_embd, n_expert}, 0);
            layer.ffn_gate_exps = create_tensor(tn(LLM_TENSOR_FFN_GATE_EXPS, "weight", i), {n_embd, n_ff, n_expert}, 0);
            layer.ffn_down_exps = create_tensor(tn(LLM_TENSOR_FFN_DOWN_EXPS, "weight", i), {n_ff, n_embd, n_expert}, 0);
            layer.ffn_up_exps   = create_tensor(tn(LLM_TENSOR_FFN_UP_EXPS,   "weight", i), {n_embd, n_ff, n_expert}, 0);
            create_tensor(tn(LLM_TENSOR_FFN_GATE_UP_EXPS, "weight", i), {n_embd, 2 * n_ff, n_expert}, skip);
        } else {
            layer.ffn_gate = create_tensor(tn(LLM_TENSOR_FFN_GATE, "weight", i), {n_embd, n_ff}, 0);
            layer.ffn_down = create_tensor(tn(LLM_TENSOR_FFN_DOWN, "weight", i), {n_ff, n_embd}, 0);
            layer.ffn_up   = create_tensor(tn(LLM_TENSOR_FFN_UP,   "weight", i), {n_embd, n_ff}, 0);
            create_tensor(tn(LLM_TENSOR_FFN_GATE_UP, "weight", i), {n_embd, 2 * n_ff}, skip);
        }
    }
}

std::unique_ptr<llm_graph_context> llama_model_zenz_hc4::build_arch_graph(const llm_graph_params & params) const {
    return std::make_unique<graph>(*this, params);
}

namespace {

// Engram の表の行番号（次数 2・3・4）。直前のトークン列のハッシュで決まる。
class llm_graph_input_zenz_engram : public llm_graph_input_i {
public:
    llm_graph_input_zenz_engram(const llama_model & model, const llama_kv_cache_context * mctx,
                                const std::array<uint32_t, 3> & masks)
        : model(model), mctx(mctx), masks(masks) {}
    virtual ~llm_graph_input_zenz_engram() = default;

    void set_input(const llama_ubatch * ubatch) override {
        // 直前 6 トークン: 区切り (172, 120, 203) の 3 バイトを飛ばして 4 次のハッシュを作るのに要る。
        constexpr uint32_t n_prev = 6;
        const uint32_t salts[3] = { 0x85ebca77u, 0xc2b2ae3du, 0x27d4eb2fu };
        const uint32_t unknown  = model.vocab.n_tokens();
        const uint32_t n_tokens = ubatch->n_tokens;

        GGML_ASSERT(ubatch->token && "zenz-hc4 needs token batches");
        for (uint32_t i = 0; i < n_tokens; ++i) {
            GGML_ASSERT(ubatch->n_seq_id[i] == 1 && "zenz-hc4 does not support tokens shared by multiple sequences");
        }

        // この ubatch のトークンは、apply_ubatch() がすでに KV のセルに書いている。
        mctx->get_prev_tokens(*ubatch, n_prev, prev);

        std::vector<int32_t> slots(3 * n_tokens);
        for (uint32_t i = 0; i < n_tokens; ++i) {
            uint32_t history[n_prev + 1] = { (uint32_t) ubatch->token[i] };
            for (uint32_t lag = 1; lag <= n_prev; ++lag) {
                const llama_token token = prev[i*n_prev + (n_prev - lag)];
                history[lag] = token == LLAMA_TOKEN_NULL ? unknown : (uint32_t) token;
            }
            const auto marker = [&](int lag) {
                return history[lag] == 203 && history[lag + 1] == 120 && history[lag + 2] == 172;
            };
            bool recent = marker(0);
            uint32_t hash = (history[recent ? 3 : 0] + 1) * 0x9e3779b1u;
            for (int lag = 1; lag <= 3; ++lag) {
                recent = recent || marker(lag);
                hash ^= (history[lag + (recent ? 3 : 0)] + 1) * salts[lag - 1];
                const uint32_t mixed = (hash ^ (hash >> 16)) * 0x7feb352du;
                slots[(lag - 1) * n_tokens + i] = (mixed ^ (mixed >> 15)) & masks[lag - 1];
            }
        }

        ggml_backend_tensor_set(ids, slots.data(), 0, slots.size() * sizeof(int32_t));
    }

    bool can_reuse(const llm_graph_params & params) override {
        mctx = static_cast<const llama_kv_cache_context *>(params.mctx);
        return ids->ne[0] == (int64_t) params.ubatch.n_tokens;
    }

    ggml_tensor * ids = nullptr; // I32 [n_tokens, 3]

    const llama_model & model;
    const llama_kv_cache_context * mctx;
    const std::array<uint32_t, 3> masks;

    std::vector<llama_token> prev;
};

} // namespace

llama_model_zenz_hc4::graph::graph(const llama_model & model, const llm_graph_params & params) : llm_graph_context(params) {
    const auto & zenz = static_cast<const llama_model_zenz_hc4 &>(model);

    const int64_t n_embd_head = hparams.n_embd_head_v();

    GGML_ASSERT(n_embd_head == hparams.n_embd_head_k());
    GGML_ASSERT(n_embd_head == n_rot);

    ggml_tensor * cur;
    ggml_tensor * inpL;

    // 残差は 4 本のストリーム [n_embd, 4, n_tokens]
    inpL = build_inp_embd(model.tok_embd);
    inpL = ggml_repeat_4d(ctx0, ggml_reshape_3d(ctx0, inpL, n_embd, 1, inpL->ne[1]), n_embd, 4, inpL->ne[1], 1);

    ggml_tensor * inp_pos = build_inp_pos();

    auto * inp_attn = build_attn_inp_kv();

    const float kq_scale = hparams.f_attention_scale == 0.0f ? 1.0f/sqrtf(float(n_embd_head)) : hparams.f_attention_scale;

    ggml_tensor * inp_out_ids = build_inp_out_ids();

    // 4 本のストリームから、重み 8 個（読み出し 4 + 書き込み 4）を作る。
    const auto route = [&](ggml_tensor * streams, ggml_tensor * weight, ggml_tensor * bias) {
        ggml_tensor * x = ggml_reshape_2d(ctx0, streams, 4 * n_embd, streams->ne[2]);
        x = ggml_rms_norm(ctx0, x, hparams.f_norm_rms_eps);
        return ggml_add(ctx0, ggml_mul_mat(ctx0, weight, x), bias);
    };

    // [n_embd, 4, n] を 4 本の和の [n_embd, n] にする。
    const auto sum_streams = [&](ggml_tensor * streams) {
        const int64_t n = streams->ne[2];
        ggml_tensor * x = ggml_cont(ctx0, ggml_permute(ctx0, streams, 1, 0, 2, 3));
        return ggml_reshape_2d(ctx0, ggml_sum_rows(ctx0, x), n_embd, n);
    };

    // 重みの前半の softmax で、ストリームを 1 本にまとめる。
    const auto mix = [&](ggml_tensor * streams, ggml_tensor * gates) {
        const int64_t n = streams->ne[2];
        ggml_tensor * w = ggml_cont(ctx0, ggml_view_2d(ctx0, gates, 4, n, gates->nb[1], 0));
        w = ggml_soft_max(ctx0, w);
        return sum_streams(ggml_mul(ctx0, streams, ggml_reshape_3d(ctx0, w, 1, 4, n)));
    };

    // 重みの後半を使って、層の出力を各ストリームへ足し戻す。
    const auto update = [&](ggml_tensor * streams, ggml_tensor * gates, ggml_tensor * delta) {
        const int64_t n = streams->ne[2];
        ggml_tensor * g = ggml_cont(ctx0, ggml_view_2d(ctx0, gates, 4, n, gates->nb[1], 4 * gates->nb[0]));
        g = ggml_scale(ctx0, ggml_sigmoid(ctx0, g), 2.0f);
        ggml_tensor * d = ggml_repeat(ctx0, ggml_reshape_3d(ctx0, delta, n_embd, 1, n), streams);
        return ggml_add(ctx0, streams, ggml_mul(ctx0, d, ggml_reshape_3d(ctx0, g, 1, 4, n)));
    };

    llm_graph_input_zenz_engram * inp_engram = nullptr;

    for (int il = 0; il < n_layer; ++il) {
        const auto & layer = model.layers[il];
        const auto & ex    = zenz.extra[il];

        ggml_tensor * attn_gates = route(inpL, ex.attn_router, ex.attn_router_b);
        cur = mix(inpL, attn_gates);

        if (ex.engram_tables[0]) {
            const int64_t n = cur->ne[1];
            if (!inp_engram) {
                std::array<uint32_t, 3> masks;
                for (int order = 0; order < 3; ++order) {
                    masks[order] = ex.engram_tables[order]->ne[1] - 1;
                }
                auto inp = std::make_unique<llm_graph_input_zenz_engram>(
                        model, static_cast<const llama_kv_cache_context *>(mctx), masks);
                inp->ids = ggml_new_tensor_2d(ctx0, GGML_TYPE_I32, ubatch.n_tokens, 3);
                ggml_set_input(inp->ids);
                cb(inp->ids, "engram_ids", -1);
                inp_engram = static_cast<llm_graph_input_zenz_engram *>(res->add_input(std::move(inp)));
            }

            ggml_tensor * found = nullptr;
            for (int order = 0; order < 3; ++order) {
                // マスクは表ごとに決まるので、Engram を持つ層の表の行数はそろっている必要がある。
                GGML_ASSERT(ex.engram_tables[order]->ne[1] - 1 == inp_engram->masks[order]);
                ggml_tensor * ids = ggml_view_1d(ctx0, inp_engram->ids, n, order * inp_engram->ids->nb[1]);
                ggml_tensor * rows = ggml_get_rows(ctx0, ex.engram_tables[order], ids);
                found = found ? ggml_concat(ctx0, found, rows, 0) : rows;
            }

            ggml_tensor * query = ggml_rms_norm(ctx0, build_lora_mm(ex.engram_query, cur), 1e-6f);
            ggml_tensor * key   = ggml_rms_norm(ctx0, build_lora_mm(ex.engram_key, found), 1e-6f);
            ggml_tensor * value = build_lora_mm(ex.engram_value, found);
            ggml_tensor * score = ggml_scale(ctx0, ggml_sum_rows(ctx0, ggml_mul(ctx0, query, key)), 1.0f/sqrtf(32.0f));
            ggml_tensor * gain  = ggml_scale(ctx0, ggml_sigmoid(ctx0, score), 2.0f);
            cur = ggml_add(ctx0, cur, ggml_mul(ctx0, value, gain));
        }

        cur = build_norm(cur, layer.attn_norm, NULL, LLM_NORM_RMS, il);
        cb(cur, "attn_norm", il);

        {
            auto [Qcur, Kcur, Vcur] = build_qkv(layer, cur, n_embd_head, n_head, n_head_kv, il);

            Qcur = ggml_rope_ext(
                    ctx0, Qcur, inp_pos, nullptr,
                    n_rot, rope_type, n_ctx_orig, freq_base, freq_scale,
                    ext_factor, attn_factor, beta_fast, beta_slow
                    );

            Kcur = ggml_rope_ext(
                    ctx0, Kcur, inp_pos, nullptr,
                    n_rot, rope_type, n_ctx_orig, freq_base, freq_scale,
                    ext_factor, attn_factor, beta_fast, beta_slow
                    );

            cb(Qcur, "Qcur", il);
            cb(Kcur, "Kcur", il);
            cb(Vcur, "Vcur", il);

            cur = build_attn(inp_attn,
                    layer.wo, layer.wo_b, layer.wo_s,
                    Qcur, Kcur, Vcur, nullptr, nullptr, nullptr, kq_scale, il);
            cb(cur, "attn_out", il);
        }

        if (il == n_layer - 1 && inp_out_ids) {
            cur = ggml_get_rows(ctx0, cur, inp_out_ids);
            ggml_tensor * flat = ggml_reshape_2d(ctx0, inpL, 4 * n_embd, inpL->ne[2]);
            inpL = ggml_reshape_3d(ctx0, ggml_get_rows(ctx0, flat, inp_out_ids), n_embd, 4, cur->ne[1]);
            attn_gates = ggml_get_rows(ctx0, attn_gates, inp_out_ids);
        }

        ggml_tensor * ffn_inp = update(inpL, attn_gates, cur);
        cb(ffn_inp, "ffn_inp", il);

        ggml_tensor * ffn_gates = route(ffn_inp, ex.ffn_router, ex.ffn_router_b);
        cur = build_norm(mix(ffn_inp, ffn_gates), layer.ffn_norm, NULL, LLM_NORM_RMS, il);
        cb(cur, "ffn_norm", il);

        if (layer.ffn_gate_inp == nullptr) {
            cur = build_ffn(cur,
                    layer.ffn_up,   NULL, NULL,
                    layer.ffn_gate, NULL, NULL,
                    layer.ffn_down, NULL, NULL,
                    NULL,
                    LLM_FFN_SILU, LLM_FFN_PAR, il);
        } else {
            // 選ぶエキスパートは 1 つで、重みは掛けない。
            const int64_t n = cur->ne[1];
            ggml_tensor * expert = ggml_argmax(ctx0, build_lora_mm(layer.ffn_gate_inp, cur));
            expert = ggml_reshape_2d(ctx0, expert, 1, n);
            ggml_tensor * rows = ggml_reshape_3d(ctx0, cur, n_embd, 1, n);
            ggml_tensor * up   = build_lora_mm_id(layer.ffn_up_exps,   rows, expert);
            ggml_tensor * gate = build_lora_mm_id(layer.ffn_gate_exps, rows, expert);
            ggml_tensor * act  = ggml_mul(ctx0, up, ggml_silu(ctx0, gate));
            cur = build_lora_mm_id(layer.ffn_down_exps, act, expert);
            cur = ggml_reshape_2d(ctx0, cur, n_embd, n);
        }
        cb(cur, "ffn_out", il);

        inpL = update(ffn_inp, ffn_gates, cur);
        cb(inpL, "l_out", il);
    }

    cur = ggml_scale(ctx0, sum_streams(inpL), 0.25f);
    cur = build_norm(cur, model.output_norm, NULL, LLM_NORM_RMS, -1);
    cb(cur, "result_norm", -1);
    res->t_embd = cur;

    cur = build_lora_mm(model.output, cur, model.output_s);
    cb(cur, "result_output", -1);
    res->t_logits = cur;

    ggml_build_forward_expand(gf, cur);
}
