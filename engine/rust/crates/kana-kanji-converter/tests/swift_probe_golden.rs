#![expect(
    clippy::unwrap_used,
    reason = "テストの補助関数。同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use std::collections::BTreeMap;

use kana_kanji_converter::file_system::decode_json_bytes;

fn from_hex(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
        .collect()
}

fn decode_like_swift(bytes: &[u8]) -> Option<String> {
    let utf8 = decode_json_bytes(bytes).ok()?;
    let items: Vec<BTreeMap<String, String>> = serde_json::from_slice(&utf8).ok()?;
    Some(
        items
            .iter()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .collect::<Vec<_>>()
            .join(";"),
    )
}

#[test]
fn json_decoder_encoding_detection_matches_swift() {
    check_json_cases(include_str!("golden/json_decode.json"), 50);
}

#[test]
fn json_decoder_bom_with_trailing_bytes_matches_swift() {
    check_json_cases(include_str!("golden/json_decode_odd.json"), 10);
}

fn check_json_cases(golden: &str, min: usize) {
    let cases: Vec<(String, String, Option<String>)> = serde_json::from_str(golden).unwrap();
    assert!(cases.len() > min);
    let bad: Vec<_> = cases
        .iter()
        .filter_map(|(name, hex, want)| {
            let got = decode_like_swift(&from_hex(hex));
            (got != *want).then(|| format!("{name} ({hex}): swift={want:?} rust={got:?}"))
        })
        .collect();
    assert!(
        bad.is_empty(),
        "{} 件が不一致:\n{}",
        bad.len(),
        bad.join("\n")
    );
}
