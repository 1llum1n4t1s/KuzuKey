//! 片仮名の読みで英単語とゲームタイトルが引けること（`dictionary-build` が `data` の `english*.tsv` と `game-titles.tsv` から足す）。

mod common;

use kuzukey_server::engine::Engine;

#[test]
fn offers_english_after_katakana() {
    let mut engine = Engine::new(common::paths("./zenz.gguf", None)).unwrap();
    // かてりうむ・さてぃす は、Mozc と azooKey の辞書に片仮名の語が無い
    for (reading, katakana, english) in [
        ("でとねーたー", "デトネーター", "detonator"),
        ("とらんすれーたー", "トランスレーター", "translator"),
        ("ぱふぉーまんす", "パフォーマンス", "performance"),
        ("かてりうむ", "カテリウム", "Caterium"),
        ("さてぃす", "サティス", "Satis"),
        (
            "あさしんくりーどゆにてぃ",
            "アサシンクリードユニティ",
            "Assassin's Creed Unity",
        ),
    ] {
        engine.clear_text();
        let texts: Vec<String> = engine
            .append_text(reading)
            .suggestions
            .into_iter()
            .map(|suggestion| suggestion.text)
            .collect();
        assert_eq!(texts[0], katakana, "{texts:?}");
        assert!(texts.iter().any(|text| text == english), "{texts:?}");
    }
}
