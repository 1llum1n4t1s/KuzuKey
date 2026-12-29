//! 辞書に足した語（`crates/dictionary/data/extra-words.tsv`）の変換。

use kuzukey_server::engine::Engine;

mod common;

/// 読みを最後まで打つと、その表記が先頭の候補になる。
#[test]
fn extra_words_are_converted_first() {
    let mut engine = Engine::new(common::paths("", None)).unwrap();
    let mut first = Vec::new();
    for keys in [
        "aーkureidaーsu",
        "whoーdoggusu",
        "aーkureidaーsuwoasobu",
        "whoーdoggusugatanosii",
        "saidopeinnwohiraku",
        "mikomittonohenkou",
        "fukadounohi",
    ] {
        engine.clear_text();
        let last = keys
            .chars()
            .map(|key| engine.append_text(&key.to_string()))
            .last()
            .unwrap();
        println!(
            "{:?}",
            last.suggestions
                .iter()
                .take(5)
                .map(|s| s.text.as_str())
                .collect::<Vec<_>>()
        );
        first.push(last.suggestions[0].text.clone());
    }
    assert_eq!(
        first,
        [
            "ARC Raiders",
            "WARDOGS",
            "ARC Raidersを遊ぶ",
            "WARDOGSが楽しい",
            "サイドペインを開く",
            "未コミットの変更",
            "不稼働の日"
        ]
    );
}
