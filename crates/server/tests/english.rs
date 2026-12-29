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

/// 表から足した英単語も、片仮名の先頭候補のすぐ後ろに並ぶ（点数のままだと、読みを区切った候補より後ろになる）
#[test]
fn english_from_the_table_follows_the_katakana_word() {
    let mut engine = Engine::new(common::paths("./zenz.gguf", None)).unwrap();
    for (reading, katakana, english) in [
        ("あふたー", "アフター", "after"),
        ("あふたぬーん", "アフタヌーン", "afternoon"),
    ] {
        engine.clear_text();
        let texts: Vec<String> = engine
            .append_text(reading)
            .suggestions
            .into_iter()
            .map(|suggestion| suggestion.text)
            .collect();
        assert_eq!(texts[..2], [katakana, english], "{texts:?}");
    }
}

#[test]
fn offers_capitalized_english_next_to_the_word() {
    let mut engine = Engine::new(common::paths("./zenz.gguf", None)).unwrap();
    let texts: Vec<String> = engine
        .append_text("さぽーと")
        .suggestions
        .into_iter()
        .map(|suggestion| suggestion.text)
        .collect();
    let at = texts.iter().position(|text| text == "support");
    assert!(at.is_some(), "{texts:?}");
    assert_eq!(
        at.and_then(|at| texts.get(at + 1)).map(String::as_str),
        Some("Support"),
        "{texts:?}"
    );
}

/// ユーザー辞書の語は、登録したとおりの表記だけを出す（選んで覚えた後も）。
#[test]
fn registered_words_are_not_capitalized() {
    let home = common::Home::new(
        "registered-english",
        r#"{"learning":{"enable":true,"threshold":1},"candidates":{"prediction":false}}"#,
    );
    std::fs::write(
        home.path().join("user_dictionary.json"),
        r#"{"entries":[
            {"reading":"ぬるぽが","word":"taro.123@example.com","pos":"proper-noun"},
            {"reading":"ほほえみぽ","word":"nurupo","pos":"noun"},
            {"reading":"ふるいたぽ","word":"gatto","pos":"short-reading"}
        ]}"#,
    )
    .unwrap();
    let mut engine = home.engine();
    for (reading, word) in [
        ("ぬるぽが", "taro.123@example.com"),
        ("ほほえみぽ", "nurupo"),
        ("ふるいたぽ", "gatto"),
    ] {
        for chosen in [false, true] {
            engine.clear_text();
            let texts: Vec<String> = engine
                .append_text(reading)
                .suggestions
                .into_iter()
                .map(|suggestion| suggestion.text)
                .collect();
            let same: Vec<&String> = texts
                .iter()
                .filter(|text| text.eq_ignore_ascii_case(word))
                .collect();
            assert_eq!(same, [word], "chosen={chosen}: {texts:?}");
            let index = texts.iter().position(|text| text == word).unwrap();
            engine.commit_text(word, i32::try_from(index).unwrap());
        }
    }
}
