//! ローマ字立ち直り（`input.roman_recovery`）の打鍵ごとの読み。

mod common;

fn readings(recovery: bool, inputs: &[&str]) -> Vec<String> {
    let json = format!(r#"{{"input":{{"roman_recovery":{recovery}}}}}"#);
    let home = common::Home::new(&format!("roman-test-{recovery}"), &json);
    let zenz = home.path().join("zenz.gguf");
    let mut engine = home.into_engine(zenz);

    inputs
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
        .collect()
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
