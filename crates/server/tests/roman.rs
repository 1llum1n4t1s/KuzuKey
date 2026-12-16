//! ローマ字立ち直り（`input.roman_recovery`）の打鍵ごとの読み。

use kuzukey_server::engine::Engine;

mod common;

fn readings(recovery: bool, inputs: &[&str]) -> Vec<String> {
    let data = std::env::temp_dir().join(format!(
        "kuzukey-roman-test-{}-{recovery}",
        std::process::id()
    ));
    std::fs::create_dir_all(&data).unwrap();
    let settings = data.join("settings.json");
    let json = format!(r#"{{"input":{{"roman_recovery":{recovery}}}}}"#);
    std::fs::write(&settings, json).unwrap();
    let mut engine = Engine::new(common::paths(data.join("zenz.gguf"), Some(settings))).unwrap();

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
