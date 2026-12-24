//! 打ち間違いの補正の計測（手で流す）。
//!
//! AJIMEE-Bench（`scripts/Measure-Quality.ps1` が `target/quality/ajimee.json` に取得する）と
//! `data/quality-daily.tsv` の読みをローマ字にして 1 打ずつ打ち、補正の点数の設定を決める。
//!
//! ```text
//! cargo test --release -p kuzukey-server --test typo_measure -- --ignored --nocapture
//! ```
//!
//! 環境変数: `KZ_TUNING`（`length_bonus,search_below,adopt,adopt_first,keep[,budget_ms]`）、`KZ_LIMIT`（件数）、
//! `KZ_SEED`（種）、`KUZUKEY_ZENZ_GGUF`（Zenzai ありにするモデル。`zenzai-cpu` の機能が要る）。

use std::path::{Path, PathBuf};
use std::time::Instant;

use kuzukey_server::engine::Engine;
use kuzukey_server::typo::{self, Tuning};

mod common;

struct Item {
    context: String,
    reading: String,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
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
        .map(|item| Item {
            context: item["context_text"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
            reading: hiragana(item["input"].as_str().unwrap()),
        })
        .collect();
    items.extend(
        include_str!("data/quality-daily.tsv")
            .lines()
            .map(|line| Item {
                context: String::new(),
                reading: line.split_once('\t').unwrap().0.to_string(),
            }),
    );
    items
}

/// ひらがなの読みを打鍵にする。打てない文字があれば None。
/// 「ん」は母音・y・n・文末の前で「nn」、「っ」は次の子音を重ねる。
fn romaji(reading: &str) -> Option<String> {
    const BASE: &str = "あa いi うu えe おo かka きki くku けke こko さsa しsi すsu せse そso たta ちti つtu てte とto なna にni ぬnu ねne のno はha ひhi ふhu へhe ほho まma みmi むmu めme もmo やya ゆyu よyo らra りri るru れre ろro わwa をwo がga ぎgi ぐgu げge ごgo ざza じzi ずzu ぜze ぞzo だda ぢdi づdu でde どdo ばba びbi ぶbu べbe ぼbo ぱpa ぴpi ぷpu ぺpe ぽpo ゔvu";
    let table: Vec<(char, &str)> = BASE
        .split(' ')
        .map(|entry| {
            let mut chars = entry.chars();
            (
                chars.next().unwrap(),
                &entry[entry.char_indices().nth(1).unwrap().0..],
            )
        })
        .collect();
    let lookup = |c: char| table.iter().find(|(k, _)| *k == c).map(|(_, r)| *r);
    let chars: Vec<char> = reading.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            'ー' => out.push('-'),
            '、' => out.push(','),
            '。' => out.push('.'),
            'ん' => {
                let next = chars.get(i + 1).and_then(|&n| lookup(n).map(|r| (n, r)));
                let plain = next.is_some_and(|(n, r)| {
                    !matches!(
                        r.chars().next(),
                        Some('a' | 'i' | 'u' | 'e' | 'o' | 'y' | 'n')
                    ) && !matches!(n, 'や' | 'ゆ' | 'よ')
                });
                out.push_str(if plain { "n" } else { "nn" });
            }
            'っ' => {
                let next = chars.get(i + 1).and_then(|&n| lookup(n))?;
                let first = next.chars().next()?;
                if matches!(first, 'a' | 'i' | 'u' | 'e' | 'o' | 'n') {
                    return None;
                }
                out.push(first);
            }
            _ => {
                let base = lookup(c)?;
                let small = chars.get(i + 1).copied();
                if let (Some(s @ ('ゃ' | 'ゅ' | 'ょ')), true) = (
                    small,
                    matches!(
                        c,
                        'き' | 'し'
                            | 'ち'
                            | 'に'
                            | 'ひ'
                            | 'み'
                            | 'り'
                            | 'ぎ'
                            | 'じ'
                            | 'ぢ'
                            | 'び'
                            | 'ぴ'
                    ),
                ) {
                    let vowel = match s {
                        'ゃ' => 'a',
                        'ゅ' => 'u',
                        _ => 'o',
                    };
                    out.push_str(&base[..base.len() - 1]);
                    out.push('y');
                    out.push(vowel);
                    i += 1;
                } else {
                    out.push_str(base);
                }
            }
        }
        i += 1;
    }
    Some(out)
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next()).unwrap() % n.max(1)
    }
}

fn neighbors(key: char) -> &'static str {
    match key {
        'q' => "wa",
        'w' => "qeas",
        'e' => "wrsd",
        'r' => "etdf",
        't' => "ryfg",
        'y' => "tugh",
        'u' => "yihj",
        'i' => "uojk",
        'o' => "ipkl",
        'p' => "ol",
        'a' => "qwsz",
        's' => "awedxz",
        'd' => "serfcx",
        'f' => "drtgvc",
        'g' => "ftyhbv",
        'h' => "gyujnb",
        'j' => "huikmn",
        'k' => "jiolm",
        'l' => "kop",
        'z' => "asx",
        'x' => "zsdc",
        'c' => "xdfv",
        'v' => "cfgb",
        'b' => "vghn",
        'n' => "bhjm",
        'm' => "njk",
        _ => "",
    }
}

/// 1 か所壊す。(種類, 壊した打鍵)
fn broken(keys: &str, rng: &mut Rng) -> Option<(&'static str, String)> {
    let letters: Vec<char> = keys.chars().collect();
    if letters.len() < 4 {
        return None;
    }
    for _ in 0..20 {
        let at = rng.below(letters.len());
        let key = letters[at];
        if !key.is_ascii_lowercase() {
            continue;
        }
        let mut copy = letters.clone();
        let kind = match rng.below(4) {
            0 => {
                if at + 1 >= copy.len() || copy[at + 1] == key || !copy[at + 1].is_ascii_lowercase()
                {
                    continue;
                }
                copy.swap(at, at + 1);
                "swap"
            }
            1 => {
                let near: Vec<char> = neighbors(key).chars().collect();
                if near.is_empty() {
                    continue;
                }
                copy[at] = near[rng.below(near.len())];
                "near"
            }
            2 => {
                copy.remove(at);
                "drop"
            }
            _ => {
                let near: Vec<char> = neighbors(key).chars().collect();
                if near.is_empty() {
                    continue;
                }
                copy.insert(at, near[rng.below(near.len())]);
                "extra"
            }
        };
        let result: String = copy.into_iter().collect();
        if result != keys {
            return Some((kind, result));
        }
    }
    None
}

fn engine(enable: bool, tuning: Tuning) -> Engine {
    let zenz = std::env::var("KUZUKEY_ZENZ_GGUF").unwrap_or_default();
    let directory = std::env::temp_dir().join("kuzukey-typo-impl");
    std::fs::create_dir_all(&directory).unwrap();
    let settings = directory.join(format!("measure-{enable}.json"));
    // 文字セットを絞る設定（候補が減る入力での確かめ用）
    let charset = std::env::var("KZ_CHARSET").unwrap_or_else(|_| "no-surrogate".to_string());
    let json = format!(
        r#"{{"zenzai":{{"enable":{},"profile":"","backend":"cpu"}},"learning":{{"enable":false}},"input":{{"typo_correction":{enable}}},"candidates":{{"charset":"{charset}"}}}}"#,
        !zenz.is_empty()
    );
    std::fs::write(&settings, json).unwrap();
    let mut engine = Engine::new(common::paths(zenz, Some(settings))).unwrap();
    engine.load_config();
    engine.set_typo_tuning(tuning);
    engine
}

struct Typed {
    /// 打ち終わりの読み
    reading: String,
    /// 1 打ごとの先頭の候補
    tops: Vec<String>,
    /// 最後の一覧（先頭から 10 件）
    list: Vec<String>,
    /// 1 打ごとの秒数
    seconds: Vec<f64>,
    /// 1 打ごとの探索の記録
    traces: Vec<typo::Trace>,
}

fn typed(engine: &mut Engine, item: &Item, keys: &str) -> Typed {
    engine.clear_text();
    engine.forget_left();
    engine.set_context(&item.context, "");
    let mut result = Typed {
        reading: String::new(),
        tops: Vec::new(),
        list: Vec::new(),
        seconds: Vec::new(),
        traces: Vec::new(),
    };
    for key in keys.chars() {
        let start = Instant::now();
        let composing = engine.append_text(&key.to_string());
        result.seconds.push(start.elapsed().as_secs_f64());
        result.traces.push(engine.typo_trace());
        result.reading.clone_from(&composing.hiragana);
        result.tops = {
            let mut tops = std::mem::take(&mut result.tops);
            tops.push(
                composing
                    .suggestions
                    .first()
                    .map(|s| format!("{}{}", s.text, s.subtext))
                    .unwrap_or_default(),
            );
            tops
        };
        result.list = composing
            .suggestions
            .iter()
            .take(10)
            .map(|s| format!("{}{}", s.text, s.subtext))
            .collect();
    }
    result
}

fn percentile(values: &mut [f64], p: usize) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap());
    values[(values.len() - 1) * p / 100]
}

fn tuning() -> Tuning {
    let mut tuning = Tuning::default();
    if let Ok(text) = std::env::var("KZ_TUNING") {
        let v: Vec<f32> = text.split(',').map(|n| n.trim().parse().unwrap()).collect();
        tuning = Tuning {
            length_bonus: v[0],
            search_below: v[1],
            adopt: v[2],
            adopt_first: v[3],
            keep: v[4],
            budget_ms: v.get(5).map_or(tuning.budget_ms, |&ms| ms as u64),
        };
    }
    tuning
}

#[test]
#[ignore = "辞書と AJIMEE-Bench が要る。手で流す"]
fn measure_typo_correction() {
    let tuning = tuning();
    eprintln!("tuning {tuning:?}");
    let limit: usize = std::env::var("KZ_LIMIT")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(usize::MAX);
    let seed: u64 = std::env::var("KZ_SEED")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(1);
    let mut on = engine(true, tuning);
    let mut off = engine(false, tuning);

    let mut items: Vec<(Item, String)> = Vec::new();
    let mut offs: Vec<Typed> = Vec::new();
    for item in self::items() {
        if items.len() >= limit {
            break;
        }
        let Some(keys) = romaji(&item.reading) else {
            continue;
        };
        // 打ち直して同じ読みになるものだけ
        let started = Instant::now();
        let result = typed(&mut off, &item, &keys);
        if items.len().is_multiple_of(20) {
            eprintln!(
                "prepared {} ({:.2}s for {keys})",
                items.len(),
                started.elapsed().as_secs_f64()
            );
        }
        if result.reading == item.reading {
            items.push((item, keys));
            offs.push(result);
        }
    }
    eprintln!("items {}", items.len());

    // 1. 正しい入力
    let mut final_changed = Vec::new();
    let mut flicker_states = 0;
    let mut flicker_items = 0;
    let mut states = 0;
    let (mut on_seconds, mut off_seconds) = (Vec::new(), Vec::new());
    let mut correct_deltas: Vec<f64> = Vec::new();
    let mut max_tried = 0;
    for (index, ((item, keys), b)) in items.iter().zip(&offs).enumerate() {
        if index % 20 == 0 {
            eprintln!("correct pass {index}");
        }
        let a = typed(&mut on, item, keys);
        on_seconds.extend(a.seconds.iter().copied());
        off_seconds.extend(b.seconds.iter().copied());
        let differing = a.tops.iter().zip(&b.tops).filter(|(x, y)| x != y).count();
        states += a.tops.len();
        flicker_states += differing;
        flicker_items += usize::from(differing > 0);
        if a.tops.last() != b.tops.last() {
            final_changed.push(format!("{keys} {:?} -> {:?}", b.tops.last(), a.tops.last()));
        }
        correct_deltas.extend(a.traces.iter().filter_map(|t| t.best_delta).map(f64::from));
        max_tried = max_tried.max(a.traces.iter().map(|t| t.tried).max().unwrap_or(0));
    }
    eprintln!(
        "CORRECT items={} final_changed={} flicker_items={} flicker_states={}/{} max_tried={}",
        items.len(),
        final_changed.len(),
        flicker_items,
        flicker_states,
        states,
        max_tried
    );
    for line in final_changed.iter().take(30) {
        eprintln!("  FINAL {line}");
    }
    eprintln!(
        "CORRECT time on p50={:.1}ms p95={:.1}ms max={:.1}ms | off p50={:.1}ms p95={:.1}ms max={:.1}ms",
        percentile(&mut on_seconds, 50) * 1000.0,
        percentile(&mut on_seconds, 95) * 1000.0,
        percentile(&mut on_seconds, 100) * 1000.0,
        percentile(&mut off_seconds, 50) * 1000.0,
        percentile(&mut off_seconds, 95) * 1000.0,
        percentile(&mut off_seconds, 100) * 1000.0,
    );
    if !correct_deltas.is_empty() {
        eprintln!(
            "CORRECT best_delta (searched states n={}) p50={:.1} p90={:.1} p99={:.1} max={:.1}",
            correct_deltas.len(),
            percentile(&mut correct_deltas, 50),
            percentile(&mut correct_deltas, 90),
            percentile(&mut correct_deltas, 99),
            percentile(&mut correct_deltas, 100)
        );
    }

    // 2. 1 か所壊した入力
    let mut rng = Rng(seed);
    let mut kinds: std::collections::BTreeMap<&str, [usize; 5]> = std::collections::BTreeMap::new();
    let mut broken_on_seconds = Vec::new();
    let mut broken_deltas: Vec<f64> = Vec::new();
    let mut misses = Vec::new();
    for ((item, keys), correct) in items.iter().zip(&offs) {
        let Some((kind, wrong)) = broken(keys, &mut rng) else {
            continue;
        };
        let expected = correct.tops.last().cloned().unwrap_or_default();
        let a = typed(&mut on, item, &wrong);
        let b = typed(&mut off, item, &wrong);
        broken_on_seconds.extend(a.seconds.iter().copied());
        broken_deltas.extend(a.traces.last().and_then(|t| t.best_delta).map(f64::from));
        let entry = kinds.entry(kind).or_default();
        entry[0] += 1;
        entry[1] += usize::from(a.tops.last() == Some(&expected));
        entry[2] += usize::from(b.tops.last() == Some(&expected));
        entry[3] += usize::from(a.list.contains(&expected));
        entry[4] += usize::from(b.list.contains(&expected));
        if a.tops.last() != Some(&expected) && misses.len() < 40 {
            misses.push(format!(
                "{kind} {keys} -> {wrong} expected {expected:?} got {:?} list2 {:?}",
                a.tops.last(),
                a.list.get(1)
            ));
        }
    }
    let mut total = [0usize; 5];
    for (kind, entry) in &kinds {
        eprintln!(
            "BROKEN {kind}: n={} top1 on={} off={} | top10 on={} off={}",
            entry[0], entry[1], entry[2], entry[3], entry[4]
        );
        for (t, e) in total.iter_mut().zip(entry) {
            *t += e;
        }
    }
    eprintln!(
        "BROKEN all: n={} top1 on={} ({:.1}%) off={} | top10 on={} off={}",
        total[0],
        total[1],
        100.0 * total[1] as f64 / total[0] as f64,
        total[2],
        total[3],
        total[4]
    );
    if !broken_deltas.is_empty() {
        eprintln!(
            "BROKEN best_delta p10={:.1} p50={:.1} p90={:.1}",
            percentile(&mut broken_deltas, 10),
            percentile(&mut broken_deltas, 50),
            percentile(&mut broken_deltas, 90)
        );
    }
    eprintln!(
        "BROKEN time on p50={:.1}ms p95={:.1}ms max={:.1}ms",
        percentile(&mut broken_on_seconds, 50) * 1000.0,
        percentile(&mut broken_on_seconds, 95) * 1000.0,
        percentile(&mut broken_on_seconds, 100) * 1000.0,
    );
    for line in misses.iter().take(25) {
        eprintln!("  MISS {line}");
    }
}

/// 探索の記録を 1 打ずつ書き出す（`KZ_DUMP` のファイル）。点数の設定は書き出した表から決める。
/// 補正は採らない設定（`adopt` を大きくする）で流す。
///
/// 行: `種類 件 打 最後か 1字あたり 差 直した打鍵が元の打鍵か 探索マイクロ秒 試した数`
#[test]
#[ignore = "辞書と AJIMEE-Bench が要る。手で流す"]
fn dump_typo_scores() {
    let dump = std::env::var("KZ_DUMP").expect("KZ_DUMP");
    let stride: usize = std::env::var("KZ_STRIDE")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(1);
    let seed: u64 = std::env::var("KZ_SEED")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(1);
    let mut on = engine(true, tuning());
    let mut rng = Rng(seed);
    let mut rows = String::new();
    let mut count = 0;
    let items = items();
    let bench = items.len() - include_str!("data/quality-daily.tsv").lines().count();
    for (index, item) in items.into_iter().enumerate() {
        // 日常の読み（後ろの quality-daily.tsv の分）は全部、AJIMEE-Bench は `stride` 件に 1 件
        if index < bench && index % stride != 0 {
            continue;
        }
        let Some(keys) = romaji(&item.reading) else {
            continue;
        };
        let correct = typed(&mut on, &item, &keys);
        if correct.reading != item.reading {
            continue;
        }
        count += 1;
        let mut write = |kind: &str, result: &Typed, original: &str| {
            for (state, trace) in result.traces.iter().enumerate() {
                rows.push_str(&format!(
                    "{kind}\t{index}\t{state}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    u8::from(state + 1 == result.traces.len()),
                    trace
                        .per_character
                        .map_or(String::new(), |v| format!("{v:.2}")),
                    trace
                        .best_delta
                        .map_or(String::new(), |v| format!("{v:.2}")),
                    u8::from(trace.best_keys.as_deref() == Some(original)),
                    trace.micros,
                    trace.tried
                ));
            }
        };
        write("correct", &correct, &keys);
        // 1 か所壊した入力を 3 通り
        for _ in 0..3 {
            let Some((kind, wrong)) = broken(&keys, &mut rng) else {
                continue;
            };
            let result = typed(&mut on, &item, &wrong);
            write(kind, &result, &keys);
        }
        if count % 10 == 0 {
            eprintln!("dumped {count} items");
            std::fs::write(&dump, &rows).unwrap();
        }
    }
    std::fs::write(&dump, &rows).unwrap();
}

/// `KZ_KEYS`（`;` 区切りの打鍵）を打って、1 打ごとの先頭の候補と探索の記録を出す。
#[test]
#[ignore = "辞書が要る。手で流す"]
fn inspect_typo_keys() {
    let keys = std::env::var("KZ_KEYS").expect("KZ_KEYS");
    let mut on = engine(true, tuning());
    let item = Item {
        context: String::new(),
        reading: String::new(),
    };
    for keys in keys.split(';') {
        let result = typed(&mut on, &item, keys);
        eprintln!("== {keys}");
        for (index, key) in keys.chars().enumerate() {
            let trace = &result.traces[index];
            eprintln!(
                "{key} {:?} per={:?} delta={:?} keys={:?} tried={} {:.1}ms total={:.1}ms",
                result.tops[index],
                trace.per_character,
                trace.best_delta,
                trace.best_keys,
                trace.tried,
                trace.micros as f64 / 1000.0,
                result.seconds[index] * 1000.0
            );
        }
        eprintln!("list {:?}", result.list);
    }
}
