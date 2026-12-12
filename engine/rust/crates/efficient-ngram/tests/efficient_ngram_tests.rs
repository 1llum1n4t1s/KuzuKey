//! `Tests/EfficientNGramTests/EfficientNGramTests.swift`（`SwiftNGramTests`）のうち、トークナイザだけで足りるものを移したもの。
//! 期待値は元のまま。元は `#if canImport(SwiftyMarisa)` の中にあり Windows では実行されないが、
//! ZenzTokenizer は marisa に依存しないので Rust では実行する。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。固定の入力・同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use efficient_ngram::{EfficientNGram, ZenzTokenizer, generate_text};
use swift_utils::characters;

fn tokenizer() -> ZenzTokenizer {
    ZenzTokenizer::new(true).expect("bundled tokenizer data")
}

/// `testTokenizers`
#[test]
fn test_tokenizers() {
    let tokenizer = tokenizer();
    let input_ids = tokenizer.encode("これは日本語です");
    assert_eq!(input_ids, [268, 262, 253, 304, 358, 698, 246, 255]);
    assert_eq!(tokenizer.decode(&input_ids), "これは日本語です");
}

/// `testTokenizerDecodedVocabBoundaryProbe`
#[test]
fn test_tokenizer_decoded_vocab_boundary_probe() {
    let tokenizer = tokenizer();
    let mut multi_scalar_token_count = 0;
    for id in 0..i64::try_from(tokenizer.vocab_size()).expect("6000 fits") {
        let decoded = tokenizer.decode(&[id]);
        if decoded.chars().count() > 1 {
            multi_scalar_token_count += 1;
        }
    }
    // decode([id]) で Unicode scalar が2以上のtokenがあるなら、strictなコードポイント単位分割ではない
    assert!(multi_scalar_token_count > 0);
}

/// `testFastTokenizerPathMatchesSlowForRepresentativeInputs`
#[test]
fn test_fast_tokenizer_path_matches_slow_for_representative_inputs() {
    let tokenizer = ZenzTokenizer::new(true).expect("bundled tokenizer data");
    let samples = [
        "これは日本語です",
        "あいうえお",
        "ガッツポーズ",
        "。、！？（）",
        "abcXYZ123",
        "2026-03-01",
        "🇯🇵",
        "❤️",
        "e\u{301}",
        "ば",
    ];
    for sample in samples {
        let fast = tokenizer.encode(sample);
        let slow = tokenizer.encode_slow(sample);
        assert_eq!(fast, slow, "mismatch for sample={sample}");
    }
}

/// Swift に無い確認: 高速経路を切ると `encode` は `encode_slow` と同じ。
#[test]
fn slow_only_tokenizer_uses_whole_text() {
    let tokenizer = ZenzTokenizer::new(false).expect("bundled tokenizer data");
    assert_eq!(
        tokenizer.encode("あ<s>い"),
        tokenizer.encode_slow("あ<s>い")
    );
}

#[test]
fn special_token_ids_and_vocab_size() {
    let tokenizer = tokenizer();
    assert_eq!(tokenizer.start_token_id(), 2);
    assert_eq!(tokenizer.end_token_id(), 3);
    assert_eq!(tokenizer.vocab_size(), 6000);
}

#[test]
fn every_vocab_token_decodes_to_a_string_without_dropping_characters() {
    // 語彙の文字がバイト表に無いと、元は停止する。同梱データでは全語彙が decode できる。
    let tokenizer = tokenizer();
    let empty = (0..6000)
        .filter(|id| tokenizer.decode(&[*id]).is_empty())
        .count();
    assert_eq!(empty, 0);
}

#[test]
fn unknown_byte_characters_become_two_unk_ids_per_character() {
    let tokenizer = tokenizer();
    // 半角空白は語彙に無いバイト文字（UTF-8 で 2 バイト）になるので [UNK] が 2 つ。
    assert_eq!(tokenizer.encode(" "), [0, 0]);
    assert_eq!(tokenizer.encode("a b"), [68, 0, 0, 69]);
    assert_eq!(tokenizer.encode("x\ny"), [91, 0, 0, 92]);
    // 空白が語彙に有る文字（\t）は普通に ID になる
    assert_eq!(tokenizer.encode("\t"), [185]);
    // 全文 encode でも同じ
    assert_eq!(tokenizer.encode_slow("a b"), [68, 0, 0, 69]);
}

#[test]
fn added_tokens_are_cut_out_only_in_whole_text_encoding() {
    let tokenizer = tokenizer();
    assert_eq!(tokenizer.encode_slow("<s>あ"), [2, 277]);
    assert_eq!(tokenizer.encode("<s>あ"), [31, 86, 33, 277]);
    assert_eq!(tokenizer.encode_slow("</s>"), [3]);
    assert_eq!(tokenizer.encode_slow(""), Vec::<i64>::new());
}

#[test]
fn decode_drops_out_of_range_ids_and_keeps_special_tokens() {
    let tokenizer = tokenizer();
    assert_eq!(tokenizer.decode(&[]), "");
    assert_eq!(tokenizer.decode(&[6000, 6001, 9999, -1]), "");
    assert_eq!(tokenizer.decode(&[2, 277]), "<s>あ");
    assert_eq!(tokenizer.decode(&[0]), "[UNK]");
}

#[test]
fn encode_decode_round_trips_for_japanese_text() {
    let tokenizer = tokenizer();
    for text in ["こんにちは世界", "ガッツポーズ", "日本語のテスト、です。"]
    {
        assert_eq!(tokenizer.decode(&tokenizer.encode(text)), text);
        assert_eq!(characters(text).len(), text.chars().count());
    }
}

/// ADR-011: Windows 版の元と同じダミー。
#[test]
fn mock_ngram_returns_uniform_probabilities() {
    let tokenizer = tokenizer();
    let model = EfficientNGram::new("base", 5, 0.75, &tokenizer);
    let probabilities = model.bulk_predict(&[2, 277]);
    assert_eq!(probabilities.len(), 6000);
    assert!(
        probabilities
            .iter()
            .all(|p| (*p - 1.0 / 6000.0).abs() == 0.0)
    );
    assert_eq!(model.bulk_predict(&[]), probabilities);
    assert_eq!(
        generate_text("あ", 0.5, &model, &model, &tokenizer, 100),
        "[Error] Unsupported"
    );
}
