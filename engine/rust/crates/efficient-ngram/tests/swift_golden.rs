//! Swift 6.4.3（swift-tokenizers）で実測した ID 列・decode 結果との照合。
//! `tests/golden/tokenizer.json` は ZenzTokenizer を実行して採取した。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。固定の入力・同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use efficient_ngram::ZenzTokenizer;
use serde::Deserialize;
use swift_utils::characters;

#[derive(Deserialize)]
struct Golden {
    /// [入力, 全文 encode, 高速経路 encode]
    enc: Vec<(String, Vec<i64>, Vec<i64>)>,
    /// [ID 列, decode 結果]
    dec: Vec<(Vec<i64>, String)>,
    #[serde(rename = "vocabDecode")]
    vocab_decode: Vec<String>,
    /// 全 Unicode スカラー（サロゲートを除く）を 256 個ずつ。各行 `"<cp>:<ids,..>\n"` の FNV-1a 64 を 16 進で
    #[serde(rename = "blockHashes")]
    block_hashes: Vec<String>,
    #[serde(rename = "startTokenID")]
    start_token_id: i64,
    #[serde(rename = "endTokenID")]
    end_token_id: i64,
    #[serde(rename = "vocabSize")]
    vocab_size: usize,
}

fn golden() -> Golden {
    serde_json::from_str(include_str!("golden/tokenizer.json")).expect("golden json")
}

#[test]
fn encode_matches_swift() {
    let g = golden();
    let fast = ZenzTokenizer::new(true).expect("data");
    let slow_only = ZenzTokenizer::new(false).expect("data");
    let mut failures = Vec::new();
    for (input, slow, fast_expected) in &g.enc {
        if fast.encode(input) != *fast_expected {
            failures.push(format!(
                "fast {input:?}: {:?} vs {fast_expected:?}",
                fast.encode(input)
            ));
        }
        if slow_only.encode(input) != *slow || fast.encode_slow(input) != *slow {
            failures.push(format!(
                "slow {input:?}: {:?} vs {slow:?}",
                slow_only.encode(input)
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} mismatches: {failures:#?}",
        failures.len()
    );
}

#[test]
fn decode_matches_swift() {
    let g = golden();
    let tokenizer = ZenzTokenizer::new(true).expect("data");
    let failures: Vec<String> = g
        .dec
        .iter()
        .filter(|(ids, out)| tokenizer.decode(ids) != *out)
        .take(20)
        .map(|(ids, out)| format!("{ids:?}: {:?} vs {out:?}", tokenizer.decode(ids)))
        .collect();
    assert!(failures.is_empty(), "mismatches (first 20): {failures:#?}");
}

#[test]
fn every_vocab_id_decodes_like_swift() {
    let g = golden();
    let tokenizer = ZenzTokenizer::new(true).expect("data");
    assert_eq!(g.vocab_decode.len(), g.vocab_size);
    for (id, expected) in g.vocab_decode.iter().enumerate() {
        let id = i64::try_from(id).expect("small");
        assert_eq!(tokenizer.decode(&[id]), *expected, "id {id}");
    }
}

#[test]
fn special_ids_match_swift() {
    let g = golden();
    let tokenizer = ZenzTokenizer::new(true).expect("data");
    assert_eq!(tokenizer.start_token_id(), g.start_token_id);
    assert_eq!(tokenizer.end_token_id(), g.end_token_id);
    assert_eq!(tokenizer.vocab_size(), g.vocab_size);
}

/// 全 Unicode スカラーの高速経路の ID 列が Swift と同じ。
#[test]
fn per_scalar_encoding_of_every_unicode_scalar_matches_swift() {
    let g = golden();
    let tokenizer = ZenzTokenizer::new(true).expect("data");
    let mut mismatched_blocks = Vec::new();
    for (block, expected) in g.block_hashes.iter().enumerate() {
        let start = u32::try_from(block).expect("small") * 256;
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for cp in start..(start + 256).min(0x11_0000) {
            let Some(scalar) = char::from_u32(cp) else {
                continue;
            };
            let ids: Vec<String> = tokenizer
                .encode(&scalar.to_string())
                .iter()
                .map(ToString::to_string)
                .collect();
            let line = format!("{cp}:{}\n", ids.join(","));
            for byte in line.bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        }
        if format!("{hash:x}") != *expected {
            mismatched_blocks.push(format!("U+{start:X}"));
        }
    }
    assert!(
        mismatched_blocks.is_empty(),
        "{} mismatched blocks: {:?}",
        mismatched_blocks.len(),
        mismatched_blocks.iter().take(20).collect::<Vec<_>>()
    );
}

/// 全文 encode（正規表現による分割・added token の切り出し）を、空白・アポストロフィ・数字・結合文字・added token を
/// 含む 215 個の入力で Swift と照合する。値は `"id,id,..."`（空は ""）。
#[test]
fn whole_text_encoding_of_tricky_inputs_matches_swift() {
    let cases: Vec<(String, String)> =
        serde_json::from_str(include_str!("golden/slow_extra.json")).expect("golden json");
    let tokenizer = ZenzTokenizer::new(false).expect("data");
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|(input, expected)| {
            let ids = tokenizer
                .encode_slow(input)
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(",");
            (ids != *expected).then(|| format!("{input:?}: {ids} vs {expected}"))
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} mismatched: {failures:#?}",
        failures.len(),
        cases.len()
    );
}

// 以下は、実測の記録に無い入力の確認。

#[test]
fn decode_drops_out_of_range_ids() {
    let tokenizer = ZenzTokenizer::new(true).expect("data");
    assert_eq!(tokenizer.decode(&[6000, 6001, 9999, -1]), "");
}

#[test]
fn encode_decode_round_trips_for_japanese_text() {
    let tokenizer = ZenzTokenizer::new(true).expect("data");
    for text in ["こんにちは世界", "ガッツポーズ", "日本語のテスト、です。"]
    {
        assert_eq!(tokenizer.decode(&tokenizer.encode(text)), text);
        assert_eq!(characters(text).len(), text.chars().count());
    }
}
