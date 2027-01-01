//! 学習の効き目と害の計測（手で流す）。学習の点数を変えたら、変更の前後で比べる。
//!
//! - 効き目: 文節と文で、先頭ではない候補を 1 度確定し、同じ読みを打ち直したときに先頭に出る割合
//! - 害: 片方の文の正解（文と文節）を覚えた後に、もう片方の文を打ったときの、先頭の正解の増減
//!
//! ```text
//! cargo test --release -p kuzukey-server --test learning_measure -- --ignored --nocapture
//! ```
//!
//! 環境変数: `KUZUKEY_MODEL`（Zenzai ありにするモデル。`zenzai-cpu` の機能が要る）、
//! `KZ_LIMIT`（効き目を測る読みの数。既定は 300）、`KZ_HARM`（害を測る文の数。既定は全部）、
//! `KZ_NORECALL`（あれば害だけを測る）、`KZ_SHOW`（あれば変わった文を出す）、
//! `KZ_SAVE`（あれば、確定するたびに学習を保存してから打ち直す）。
//! AJIMEE-Bench は `scripts/Measure-Quality.ps1` が `target/quality/ajimee.json` に取得する。

use kuzukey_server::engine::Engine;
use shared::proto::edit_clauses_request::Action;
use unicode_normalization::UnicodeNormalization;

mod common;

struct Item {
    reading: String,
    expected: Vec<String>,
}

fn table(data: &str) -> Vec<Item> {
    data.lines()
        .map(|line| {
            let (reading, expected) = line.split_once('\t').unwrap();
            Item {
                reading: reading.to_string(),
                expected: expected.split('|').map(str::to_string).collect(),
            }
        })
        .collect()
}

fn bench() -> Vec<Item> {
    let file = common::root().join("target/quality/ajimee.json");
    let text = std::fs::read_to_string(file)
        .expect("先に scripts/Measure-Quality.ps1 で AJIMEE-Bench を取得してください");
    let bench: serde_json::Value = serde_json::from_str(&text).unwrap();
    bench
        .as_array()
        .unwrap()
        .iter()
        .map(|item| Item {
            reading: item["input"]
                .as_str()
                .unwrap()
                .chars()
                .map(|c| match c {
                    'ァ'..='ヶ' => char::from_u32(u32::from(c) - 0x60).unwrap_or(c),
                    _ => c,
                })
                .collect(),
            expected: item["expected_output"]
                .as_array()
                .unwrap()
                .iter()
                .map(|text| text.as_str().unwrap().to_string())
                .collect(),
        })
        .collect()
}

fn normalized(text: &str) -> String {
    text.nfkc().collect::<String>().replace('。', "")
}

/// 読み全体を使う候補の (位置, 文字列)。`typed` なら 1 字ずつ打つ。
fn whole_candidates(engine: &mut Engine, reading: &str, typed: bool) -> Vec<(i32, String)> {
    engine.clear_text();
    engine.forget_left();
    engine.set_context("", "");
    let keys: Vec<String> = if typed {
        reading.chars().map(String::from).collect()
    } else {
        vec![reading.to_string()]
    };
    let mut suggestions = Vec::new();
    for key in keys {
        suggestions = engine.append_text(&key).suggestions;
    }
    suggestions
        .into_iter()
        .enumerate()
        .filter(|(_, s)| s.subtext.is_empty())
        .map(|(index, s)| (i32::try_from(index).unwrap(), s.text))
        .collect()
}

fn top(engine: &mut Engine, reading: &str) -> String {
    let candidates = whole_candidates(engine, reading, true);
    candidates
        .into_iter()
        .next()
        .map(|c| c.1)
        .unwrap_or_default()
}

/// 文を文節に分けて、(読み, 表記) を返す。
fn clauses(engine: &mut Engine, reading: &str) -> Vec<(String, String)> {
    whole_candidates(engine, reading, false);
    let response = engine.edit_clauses(Action::Start, 0);
    let result = response
        .clauses
        .into_iter()
        .map(|clause| (clause.reading, clause.text))
        .collect();
    engine.clear_text();
    result
}

/// `text` が候補にあれば確定して覚える。
fn choose(engine: &mut Engine, reading: &str, texts: &[String]) -> bool {
    let candidates = whole_candidates(engine, reading, false);
    let found = candidates
        .iter()
        .find(|(_, text)| texts.iter().any(|t| normalized(t) == normalized(text)));
    let Some((index, text)) = found else {
        return false;
    };
    engine.commit_text(text, *index);
    true
}

/// `train` の正解を覚えた後の `test` の先頭と、覚える前の先頭を比べる。
fn harm(engine: &mut Engine, name: &str, train: &[Item], test: &[Item]) {
    let correct = |item: &Item, text: &str| {
        item.expected
            .iter()
            .any(|expected| normalized(expected) == normalized(text))
    };
    engine.reset_learning().unwrap();
    let before: Vec<String> = test.iter().map(|i| top(engine, &i.reading)).collect();
    let parts: Vec<Vec<(String, String)>> = train
        .iter()
        .map(|item| {
            let parts = clauses(engine, &item.reading);
            let text: String = parts.iter().map(|(_, text)| text.as_str()).collect();
            if correct(item, &text) {
                parts
            } else {
                Vec::new()
            }
        })
        .collect();
    let mut learned = 0;
    for (item, parts) in train.iter().zip(&parts) {
        learned += usize::from(choose(engine, &item.reading, &item.expected));
        for (reading, text) in parts {
            learned += usize::from(choose(engine, reading, std::slice::from_ref(text)));
        }
    }
    let (mut fixed, mut broke, mut changed, mut right) = (0, 0, 0, 0);
    for (item, old) in test.iter().zip(&before) {
        let new = top(engine, &item.reading);
        let (was, is) = (correct(item, old), correct(item, &new));
        right += usize::from(was);
        fixed += usize::from(!was && is);
        broke += usize::from(was && !is);
        if *old != new {
            changed += 1;
            if std::env::var_os("KZ_SHOW").is_some() {
                let mark = if is { '+' } else { '-' };
                println!("{mark} {old} -> {new} ({})", item.expected[0]);
            }
        }
    }
    println!(
        "harm {name}: learned={learned} n={} right={right} fixed={fixed} broke={broke} changed={changed}",
        test.len()
    );
}

/// 文の中の 1 つの文節だけ別の候補を選んで確定し、同じ文を打ち直したときに、選んだ文が先頭に出る割合。
fn recall_in_sentence(engine: &mut Engine, items: &[Item], limit: usize) {
    for rank in [1, 2] {
        let (mut count, mut kept) = (0, 0);
        for (at, item) in items.iter().take(limit).enumerate() {
            engine.reset_learning().unwrap();
            whole_candidates(engine, &item.reading, false);
            let mut response = engine.edit_clauses(Action::Start, 0);
            let clauses = response.clauses.len();
            if clauses < 2 {
                continue;
            }
            for _ in 0..at % clauses {
                response = engine.edit_clauses(Action::Focus, 1);
            }
            if response.candidates.len() <= rank {
                continue;
            }
            let selected = engine.edit_clauses(Action::Select, i32::try_from(rank).unwrap());
            let text: String = selected.clauses.iter().map(|c| c.text.as_str()).collect();
            engine.commit_text(&text, 0);
            count += 1;
            let new = top(engine, &item.reading);
            if new == text {
                kept += 1;
            } else if std::env::var_os("KZ_SHOW").is_some() {
                println!("lost in-sentence {rank}: {text} -> {new}");
            }
        }
        println!("recall in-sentence rank={rank}: {kept}/{count}");
    }
}

/// 全体からまんべんなく選んだ `limit` 件まで。
fn evenly(items: Vec<Item>, limit: usize) -> Vec<Item> {
    let step = items.len().div_ceil(limit).max(1);
    items.into_iter().step_by(step).collect()
}

#[test]
#[ignore = "AJIMEE-Bench が要り、時間がかかる"]
fn measure_learning() {
    let model = std::env::var("KUZUKEY_MODEL").unwrap_or_default();
    let limit = std::env::var("KZ_LIMIT").map_or(300, |limit| limit.parse().unwrap());
    let json = format!(
        r#"{{"zenzai":{{"enable":{},"profile":"","backend":"cpu"}},"learning":{{"enable":true,"threshold":1}},"input":{{"typo_correction":false}}}}"#,
        !model.is_empty()
    );
    let mut engine = common::Home::new("learning-measure", &json).into_engine(model);
    engine.load_config();
    #[cfg(feature = "zenzai")]
    if let Some(model) = engine.sentence_model() {
        model.wait();
    }

    let mut written = table(include_str!("data/quality-daily.tsv"));
    written.extend(table(include_str!("data/quality-spoken.tsv")));
    let mut other = table(include_str!("data/quality-chat.tsv"));
    other.extend(bench());

    let mut readings: Vec<String> = Vec::new();
    for item in &written {
        for (reading, _) in clauses(&mut engine, &item.reading) {
            if reading.chars().count() > 1 && !readings.contains(&reading) {
                readings.push(reading);
            }
        }
    }
    readings.truncate(limit);
    let sentences: Vec<String> = other
        .iter()
        .take(limit)
        .map(|i| i.reading.clone())
        .collect();
    for (name, readings) in [("clause", &readings), ("sentence", &sentences)] {
        for rank in [1, 2, 4] {
            let (mut count, mut kept) = (0, 0);
            for reading in readings {
                engine.reset_learning().unwrap();
                let candidates = whole_candidates(&mut engine, reading, false);
                let Some((index, text)) = candidates.get(rank).cloned() else {
                    continue;
                };
                engine.commit_text(&text, index);
                if std::env::var_os("KZ_SAVE").is_some() {
                    engine.save_learning();
                }
                count += 1;
                let new = top(&mut engine, reading);
                if new == text {
                    kept += 1;
                } else if std::env::var_os("KZ_SHOW").is_some() {
                    println!("lost {name} {rank}: {text} -> {new}");
                }
            }
            println!("recall {name} rank={rank}: {kept}/{count}");
        }
    }

    if std::env::var_os("KZ_NORECALL").is_none() {
        recall_in_sentence(&mut engine, &written, limit);
        recall_in_sentence(&mut engine, &other, limit);
    }

    if let Ok(limit) = std::env::var("KZ_HARM") {
        let limit = limit.parse().unwrap();
        written = evenly(written, limit);
        other = evenly(other, limit);
    }
    harm(&mut engine, "written->other", &written, &other);
    harm(&mut engine, "other->written", &other, &written);
}
