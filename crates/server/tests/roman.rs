//! ローマ字立ち直り（`input.roman_recovery`）の打鍵ごとの読み。

use std::path::PathBuf;

use kuzukey_server::engine::{Engine, EnginePaths};

fn readings(recovery: bool, inputs: &[&str]) -> Vec<String> {
    let storage = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary");
    let data = std::env::temp_dir().join(format!(
        "kuzukey-roman-test-{}-{recovery}",
        std::process::id()
    ));
    std::fs::create_dir_all(&data).unwrap();
    let settings = data.join("settings.json");
    let json = format!(r#"{{"input":{{"roman_recovery":{recovery}}}}}"#);
    std::fs::write(&settings, json).unwrap();
    let mut engine = Engine::new(EnginePaths {
        dictionary_directory: storage.join("azooKey_dictionary_storage/Dictionary"),
        emoji_dictionary_file: storage
            .join("azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E15.1.txt"),
        zenzai_weight_file: data.join("zenz.gguf"),
        settings_file: Some(settings),
    })
    .unwrap();

    let readings = inputs
        .iter()
        .map(|input| {
            engine.clear_text();
            // client と同じく、1 打鍵ずつ送る
            input
                .chars()
                .map(|key| engine.append_text(&key.to_string()).hiragana)
                .last()
                .unwrap()
        })
        .collect();
    std::fs::remove_dir_all(&data).unwrap();
    readings
}

#[test]
fn repeated_w_stays_as_typed_only_with_roman_recovery() {
    let inputs = [
        "w", "ww", "wwwww", "wwa", "wwwa", "nwwa", "kka", "wa", "kusawwww",
    ];
    assert_eq!(
        readings(true, &inputs),
        [
            "w",
            "ww",
            "wwwww",
            "っわ",
            "wwwあ",
            "んっわ",
            "っか",
            "わ",
            "くさwwww"
        ]
    );
    assert_eq!(
        readings(false, &["ww", "wwwww", "wwa"]),
        ["っw", "っっっっw", "っわ"]
    );
}
