//! `Tests/KanaKanjiConverterModuleTests/ConverterAPI/CandidateTests.swift` の移植（1 件）。期待値は元のまま。

use std::collections::HashSet;

use kana_kanji_converter::converter_api::Candidate;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use kana_kanji_converter::input_management::ComposingCount;

fn element(word: &str, ruby: &str, cid: i64, mid: i64, value: f32) -> DicdataElement {
    DicdataElement::with_cid(
        word,
        ruby,
        cid,
        mid,
        value,
        0.0,
        DicdataElementMetadata::EMPTY,
    )
}

// テンプレートのパース
#[test]
fn test_parse_template() {
    {
        let text = r#"<random type="int" value="1,3">"#;
        let candidate = Candidate::simple(
            text,
            -40.0,
            ComposingCount::InputCount(4),
            5,
            vec![element(text, "サイコロ", 0, 5, -40.0)],
        );
        // ランダムなので繰り返し実行しておく
        for _ in 0..10 {
            let mut candidate2 = candidate.clone();
            candidate2.parse_template();
            println!("{}", candidate2.text);
            let allowed: HashSet<String> = (1..=3).map(|i: i32| i.to_string()).collect();
            assert!(allowed.contains(&candidate2.text));
            assert_eq!(candidate.value, candidate2.value);
            assert_eq!(candidate.composing_count, candidate2.composing_count);
            assert_eq!(candidate.last_mid, candidate2.last_mid);
            assert_eq!(candidate.data, candidate2.data);
            assert_eq!(candidate.actions, candidate2.actions);
        }
    }
    {
        let text = r"\n";
        let candidate = Candidate::simple(
            text,
            0.0,
            ComposingCount::InputCount(0),
            0,
            vec![element(text, "", 0, 0, 0.0)],
        );
        let mut candidate2 = candidate.clone();
        candidate2.parse_template();
        assert_eq!(candidate.text, candidate2.text);
    }
}
