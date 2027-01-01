//! 変換の品質の計測（手で流す）。`scripts/Measure-Quality.ps1` がベンチマークを取得して流す。
//!
//! AJIMEE-Bench と `data/quality-daily.tsv`・`data/quality-spoken.tsv`（話し言葉）・`data/quality-chat.tsv`（RealPersonaChat から作った雑談）を、1 字ずつ打った場合（入力中の変換）と、読みをまとめて
//! 渡した場合（`whole`。再変換の代わりの測り方で、`reconvert` は通さない）と、`reconvert` を通した場合の 3 通りで変換し、1 番目・10 番目までの正解率と文字の誤り率を出す。
//! 1 件ずつの結果は `target/quality/<名前>-<打ち方>.tsv` に書くので、変更の前後を diff で比べる。

#![cfg(feature = "zenzai-cpu")]

use std::time::Instant;

use kuzukey_server::engine::Engine;
use kuzukey_server::reading::Segment;
use unicode_normalization::UnicodeNormalization;

mod common;

use common::root;

struct Item {
    group: &'static str,
    context: String,
    reading: String,
    expected: Vec<String>,
}

struct Scored {
    top1: bool,
    top10: bool,
    cer: f64,
}

fn hiragana(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'ァ'..='ヶ' => char::from_u32(u32::from(c) - 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn items() -> Vec<Item> {
    let bench = std::fs::read_to_string(root().join("target/quality/ajimee.json"))
        .expect("先に scripts/Measure-Quality.ps1 で AJIMEE-Bench を取得してください");
    let bench: serde_json::Value = serde_json::from_str(&bench).unwrap();
    let mut items: Vec<Item> = bench
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            let context = item["context_text"].as_str().unwrap_or_default();
            Item {
                group: if context.is_empty() {
                    "ajimee-noctx"
                } else {
                    "ajimee-ctx"
                },
                context: context.to_string(),
                reading: hiragana(item["input"].as_str().unwrap()),
                expected: item["expected_output"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|text| text.as_str().unwrap().to_string())
                    .collect(),
            }
        })
        .collect();
    for (group, data) in [
        ("daily", include_str!("data/quality-daily.tsv")),
        ("spoken", include_str!("data/quality-spoken.tsv")),
        ("chat", include_str!("data/quality-chat.tsv")),
    ] {
        items.extend(data.lines().map(|line| {
            let (reading, expected) = line.split_once('\t').unwrap();
            Item {
                group,
                context: String::new(),
                reading: reading.to_string(),
                expected: expected.split('|').map(str::to_string).collect(),
            }
        }));
    }
    items
}

/// 全角・半角と末尾の句点の違いは数えない。
fn normalized(text: &str) -> Vec<char> {
    let text: String = text.nfkc().collect();
    text.trim_end_matches('。').chars().collect()
}

fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let replaced = diagonal + usize::from(x != y);
            diagonal = row[j + 1];
            row[j + 1] = replaced.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

fn score(candidates: &[String], expected: &[String]) -> Scored {
    let expected: Vec<Vec<char>> = expected.iter().map(|text| normalized(text)).collect();
    let candidates: Vec<Vec<char>> = candidates.iter().map(|text| normalized(text)).collect();
    let top = candidates.first().cloned().unwrap_or_default();
    Scored {
        top1: expected.contains(&top),
        top10: candidates.iter().take(10).any(|c| expected.contains(c)),
        cer: expected
            .iter()
            .map(|e| distance(&top, e) as f64 / e.len().max(1) as f64)
            .fold(f64::MAX, f64::min),
    }
}

/// 変換した候補と、打鍵ごとの時間（ミリ秒）を返す。
fn convert(
    engine: &mut Engine,
    item: &Item,
    typed: bool,
    reconvert: bool,
    times: &mut Vec<u128>,
) -> Vec<String> {
    engine.clear_text();
    engine.forget_left();
    engine.set_context(&item.context, "");
    if reconvert {
        let start = Instant::now();
        let response = engine.reconvert(&[Segment {
            text: String::new(),
            reading: item.reading.clone(),
        }]);
        times.push(start.elapsed().as_millis());
        return response
            .composing_text
            .map(|composing| {
                composing
                    .suggestions
                    .iter()
                    .map(|s| format!("{}{}", s.text, s.subtext))
                    .collect()
            })
            .unwrap_or_default();
    }
    let keys: Vec<String> = if typed {
        item.reading.chars().map(String::from).collect()
    } else {
        vec![item.reading.clone()]
    };
    let mut candidates = Vec::new();
    for key in keys {
        let start = Instant::now();
        let composing = engine.append_text(&key);
        times.push(start.elapsed().as_millis());
        candidates = composing
            .suggestions
            .iter()
            .map(|s| format!("{}{}", s.text, s.subtext))
            .collect();
    }
    candidates
}

/// 前に測った結果（`base`）と 1 件ずつ比べ、直った数・悪くなった数・先頭が変わった候補を出す。
fn compare(base: &str, mode: &str, name: &str, rows: &[String]) {
    let file = root().join(format!("target/quality/{base}-{mode}.tsv"));
    let before =
        std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let before: Vec<&str> = before.lines().collect();
    assert_eq!(
        before.len(),
        rows.len(),
        "問題の数が違います: {}",
        file.display()
    );
    let (mut fixed, mut broke, mut changed) = (0, 0, 0);
    for (old, new) in before.iter().zip(rows) {
        let old: Vec<&str> = old.split('\t').collect();
        let new: Vec<&str> = new.split('\t').collect();
        fixed += usize::from(old[1] == "0" && new[1] == "1");
        broke += usize::from(old[1] == "1" && new[1] == "0");
        if old[4] != new[4] {
            changed += 1;
            println!("{mode} {} | {} -> {}", new[0], old[4], new[4]);
        }
    }
    println!("{base} -> {name} {mode}: changed={changed} fixed={fixed} broke={broke}");
}

#[test]
#[ignore = "Zenzai のモデルと AJIMEE-Bench が要る"]
fn measure_quality() {
    let model = std::env::var("KUZUKEY_MODEL").expect("KUZUKEY_MODEL");
    let zenzai = std::env::var("KUZUKEY_QUALITY_ZENZAI").as_deref() != Ok("off");
    let name = std::env::var("KUZUKEY_QUALITY_NAME").unwrap_or_else(|_| "current".to_string());

    let directory = root().join("target/quality/settings");
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let settings = directory.join("settings.json");
    let typo = std::env::var("KUZUKEY_QUALITY_TYPO").as_deref() != Ok("off");
    let json = format!(
        r#"{{"zenzai":{{"enable":{zenzai},"profile":""}},"learning":{{"enable":false}},"input":{{"typo_correction":{typo}}}}}"#
    );
    std::fs::write(&settings, json).unwrap();
    let mut engine = Engine::new(common::paths(model, Some(settings))).unwrap();
    engine.load_config();
    let start = Instant::now();
    if let Some(model) = engine.sentence_model() {
        let fast = start.elapsed().as_millis();
        model.wait();
        println!("load: {fast} ms, all {} ms", start.elapsed().as_millis());
    }

    let items = items();
    for (mode, typed, reconvert) in [
        ("typed", true, false),
        ("whole", false, false),
        ("reconvert", false, true),
    ] {
        if std::env::var("KUZUKEY_QUALITY_MODE").is_ok_and(|only| only != mode) {
            continue;
        }
        let mut times = Vec::new();
        let mut rows = Vec::new();
        let mut scores = Vec::new();
        for item in &items {
            let candidates = convert(&mut engine, item, typed, reconvert, &mut times);
            let scored = score(&candidates, &item.expected);
            rows.push(format!(
                "{}\t{}\t{}\t{:.3}\t{}\t{}",
                item.group,
                u8::from(scored.top1),
                u8::from(scored.top10),
                scored.cer,
                candidates.first().map(String::as_str).unwrap_or_default(),
                item.expected[0]
            ));
            scores.push((item.group, scored));
        }
        if let Ok(base) = std::env::var("KUZUKEY_QUALITY_BASE") {
            compare(&base, mode, &name, &rows);
        }
        let file = root().join(format!("target/quality/{name}-{mode}.tsv"));
        std::fs::write(file, rows.join("\n")).unwrap();
        times.sort_unstable();
        println!(
            "{name} {mode}: p50={}ms p95={}ms",
            times[times.len() / 2],
            times[times.len() * 95 / 100]
        );
        for group in ["ajimee-ctx", "ajimee-noctx", "daily", "spoken", "chat"] {
            let group_scores: Vec<&Scored> = scores
                .iter()
                .filter(|(g, _)| *g == group)
                .map(|(_, s)| s)
                .collect();
            let count = group_scores.len();
            assert!(count > 0, "{group}");
            let percent = |sum: f64| 100.0 * sum / count as f64;
            println!(
                "{name} {mode} {group:12} n={count} top1={:.1} top10={:.1} cer={:.1}",
                percent(group_scores.iter().filter(|s| s.top1).count() as f64),
                percent(group_scores.iter().filter(|s| s.top10).count() as f64),
                percent(group_scores.iter().map(|s| s.cer).sum()),
            );
        }
    }
}
