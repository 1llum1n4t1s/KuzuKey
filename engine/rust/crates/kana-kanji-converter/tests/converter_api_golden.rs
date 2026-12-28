//! Swift 6.4.3（Windows）の元の ConverterAPI を実辞書（Zenzai なし）で動かして採取した値との照合。
//! `tests/golden/api_*.json`・`template_golden.json` は `tools/swift-golden/converter` の `ApiGolden` が書いたもの。
//!
//! - `api`: `KanaKanjiConverter.requestCandidates` の最終候補一覧（文字列・読み・値のビット列・順序）。
//!   値の降順に並ぶ候補を、値が完全に等しいものごとのグループにして、グループの並びは順序込み、グループの中は順不同で比べる
//!   （同点候補の順は ADR-010 の既知の差）。N_best や予測の件数で切れる最後のグループは、値と件数だけ比べる。
//!   `parseTemplate` を通った候補（実行時刻・乱数で変わる）の text は、data の word の連結で比べる。
//! - `template`: `DateFormatter` の書式（和暦・曜日・午前午後など）の文字列。
//! - `width`: `applyingTransform(.fullwidthToHalfwidth, reverse:)` の対応表。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use std::fs;
use std::path::{Path, PathBuf};

use kana_kanji_converter::converter_api::convert_request_options::{
    RequestQuery, TypoCorrectionMode, ZenzaiMode,
};
use kana_kanji_converter::converter_api::date_format::{
    CalendarIdentifier, DateFormatter, LocaleIdentifier,
};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::width_transform::fullwidth_to_halfwidth;
use kana_kanji_converter::converter_api::{
    Candidate, ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::{
    ComposingCount, ComposingText, InputStyle, InputTableID,
};
use serde::{Deserialize, Serialize};

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn storage(sub: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary")
        .join(sub)
}

fn read<T: for<'de> Deserialize<'de>>(name: &str) -> T {
    let text = fs::read_to_string(golden_dir().join(name)).expect("read golden");
    serde_json::from_str(&text).expect("parse golden")
}

// MARK: - template

#[derive(Deserialize)]
struct TemplateCaseJ {
    format: String,
    #[serde(rename = "type")]
    kind: String,
    language: String,
    seconds: f64,
    #[serde(rename = "tzOffset")]
    tz_offset: i64,
    result: String,
}

#[test]
fn test_date_formatter_matches_swift() {
    let cases: Vec<TemplateCaseJ> = read("template_golden.json");
    assert!(!cases.is_empty());
    let mut diffs = Vec::new();
    for c in &cases {
        let formatter = DateFormatter::new(
            if c.language == "ja_JP" {
                LocaleIdentifier::JaJP
            } else {
                LocaleIdentifier::EnUS
            },
            if c.kind == "japanese" {
                CalendarIdentifier::Japanese
            } else {
                CalendarIdentifier::Gregorian
            },
            &c.format,
        );
        let got = formatter.string(c.seconds, c.tz_offset);
        if got != c.result {
            diffs.push(format!(
                "[{} {} {:?}] t={} tz={}: swift={:?} rust={:?}",
                c.kind, c.language, c.format, c.seconds, c.tz_offset, c.result, got
            ));
        }
    }
    assert!(
        diffs.is_empty(),
        "{} / {} 件が違う\n{}",
        diffs.len(),
        cases.len(),
        diffs
            .iter()
            .take(60)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

// MARK: - width

#[derive(Deserialize)]
struct WidthJ {
    forward: Vec<Vec<String>>,
    reverse: Vec<Vec<String>>,
}

#[test]
fn test_width_transform_matches_swift() {
    let width: WidthJ = read("api_width.json");
    let mut changed_forward = std::collections::HashSet::new();
    let mut changed_reverse = std::collections::HashSet::new();
    for pair in &width.forward {
        assert_eq!(
            fullwidth_to_halfwidth(&pair[0], false),
            pair[1],
            "forward {:?}",
            pair[0]
        );
        changed_forward.insert(pair[0].clone());
    }
    for pair in &width.reverse {
        assert_eq!(
            fullwidth_to_halfwidth(&pair[0], true),
            pair[1],
            "reverse {:?}",
            pair[0]
        );
        changed_reverse.insert(pair[0].clone());
    }
    // 表に無い文字は変わらない
    for v in 0_u32..0x3_0000 {
        let Some(c) = char::from_u32(v) else { continue };
        let s = c.to_string();
        if !changed_forward.contains(&s) {
            assert_eq!(fullwidth_to_halfwidth(&s, false), s);
        }
        if !changed_reverse.contains(&s) {
            assert_eq!(fullwidth_to_halfwidth(&s, true), s);
        }
    }
}

// MARK: - api

#[derive(Deserialize)]
struct ApiCaseJ {
    id: String,
    text: String,
    style: String,
    #[serde(rename = "nBest")]
    n_best: isize,
    typo: String,
    #[serde(rename = "enRoman")]
    en_roman: bool,
    kb: String,
    #[serde(rename = "jaPred")]
    ja_pred: String,
    #[serde(rename = "enPred")]
    en_pred: String,
    #[serde(rename = "fullWidth")]
    full_width: bool,
    #[serde(rename = "halfWidth")]
    half_width: bool,
    query: String,
    providers: String,
    learn: bool,
    emoji: bool,
}

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq, Debug)]
struct ApiCandJ {
    text: String,
    ruby: String,
    value: u32,
    composing: String,
    #[serde(rename = "lastMid")]
    last_mid: i64,
    #[serde(rename = "nData")]
    n_data: usize,
}

#[derive(Deserialize, Serialize, Default, Clone)]
struct ApiRunJ {
    main: Vec<ApiCandJ>,
    first: Vec<ApiCandJ>,
    prediction: Vec<ApiCandJ>,
    english: Vec<ApiCandJ>,
}

#[derive(Deserialize)]
struct ApiResultJ {
    id: String,
    runs: Vec<ApiRunJ>,
}

fn composing_string(c: &ComposingCount) -> String {
    match c {
        ComposingCount::InputCount(n) => format!("i{n}"),
        ComposingCount::SurfaceCount(n) => format!("s{n}"),
        ComposingCount::Composite(l, r) => {
            format!("({},{})", composing_string(l), composing_string(r))
        }
    }
}

/// `goldenText`（`parseTemplate` を通った候補は data の word の連結に置き換える）
fn golden_text(c: &Candidate) -> String {
    let words: String = c.data.iter().map(|d| d.word.as_str()).collect();
    if words != c.text && words.contains('<') {
        format!("TEMPLATE:{words}")
    } else {
        c.text.clone()
    }
}

fn summarize(candidates: &[Candidate]) -> Vec<ApiCandJ> {
    candidates
        .iter()
        .map(|c| ApiCandJ {
            text: golden_text(c),
            ruby: c.data.iter().map(|d| d.ruby.as_str()).collect(),
            value: c.value.to_bits(),
            composing: composing_string(&c.composing_count),
            last_mid: c.last_mid,
            n_data: c.data.len(),
        })
        .collect()
}

fn prediction_mode(s: &str) -> PredictionMode {
    match s {
        "autoMix" => PredictionMode::AutoMix,
        "manualMix" => PredictionMode::ManualMix,
        _ => PredictionMode::Disabled,
    }
}

fn run_case(c: &ApiCaseJ, dictionary: &Path, emoji_file: &Path) -> Vec<ApiRunJ> {
    let memory = std::env::temp_dir().join(format!(
        "ApiGoldenRust-{}-{}",
        std::process::id(),
        c.id.replace(['/', '\\', ':'], "_")
    ));
    let _ = fs::remove_dir_all(&memory);
    fs::create_dir_all(&memory).expect("create memory dir");
    let emoji_file = emoji_file.to_path_buf();
    let mut options = ConvertRequestOptions::new(
        usize::try_from(c.n_best).expect("N_best"),
        prediction_mode(&c.ja_pred),
        prediction_mode(&c.en_pred),
        if c.kb == "en_US" {
            KeyboardLanguage::EnUS
        } else {
            KeyboardLanguage::JaJP
        },
        c.en_roman,
        c.full_width,
        c.half_width,
        if c.learn {
            LearningType::InputAndOutput
        } else {
            LearningType::Nothing
        },
        65536,
        false,
        memory.clone(),
        PathBuf::new(),
        if c.emoji {
            TextReplacer::new(move || emoji_file)
        } else {
            TextReplacer::empty()
        },
        Some(if c.providers == "default" {
            KanaKanjiConverter::default_special_candidate_providers()
        } else {
            Vec::new()
        }),
        ZenzaiMode::off(),
        false,
        false,
        match c.typo.as_str() {
            "enabled" => TypoCorrectionMode::Enabled,
            "disabled" => TypoCorrectionMode::Disabled,
            _ => TypoCorrectionMode::Automatic,
        },
        Some(
            kana_kanji_converter::converter_api::convert_request_options::Metadata::new(
                "api golden",
            ),
        ),
    );
    if c.query == "exact" {
        options.request_query = RequestQuery::PerfectMatch;
    }
    let style = match c.style.as_str() {
        "roman" => InputStyle::Roman2Kana,
        "azik" => InputStyle::Mapped(InputTableID::DefaultAZIK),
        _ => InputStyle::Direct,
    };
    let mut converter = KanaKanjiConverter::with_dictionary_url(dictionary, false);
    let mut composing = ComposingText::default();
    composing.insert_str_at_cursor_position(&c.text, &style);
    let mut runs = Vec::new();
    let record = |r: &kana_kanji_converter::converter_api::ConversionResult| ApiRunJ {
        main: summarize(&r.main_results),
        first: summarize(&r.first_clause_results),
        prediction: summarize(&r.prediction_results),
        english: summarize(&r.english_prediction_results),
    };
    let r1 = converter.request_candidates(&composing, &options);
    runs.push(record(&r1));
    if c.learn
        && let Some(top) = r1.main_results.first()
    {
        converter.set_completed_data(top.clone());
        converter.update_learning_data(top);
        converter.commit_update_learning_data().expect("save");
        let r2 = converter.request_candidates(&composing, &options);
        runs.push(record(&r2));
    }
    let _ = fs::remove_dir_all(&memory);
    runs
}

/// 値の降順に並んだ一覧を、値が完全に等しいものごとのグループにする。
fn groups(list: &[ApiCandJ]) -> Vec<(u32, Vec<String>)> {
    let mut out: Vec<(u32, Vec<String>)> = Vec::new();
    for item in list {
        let key = serde_json::to_string(item).expect("serialize");
        match out.last_mut() {
            Some((value, members)) if *value == item.value => members.push(key),
            _ => out.push((item.value, vec![key])),
        }
    }
    out
}

fn compare_list(name: &str, swift: &[ApiCandJ], rust: &[ApiCandJ], cut: bool) -> Option<String> {
    if swift.len() != rust.len() {
        return Some(format!(
            "{name}: 件数 swift={} rust={}\n  swift: {:?}\n  rust:  {:?}",
            swift.len(),
            rust.len(),
            swift.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
            rust.iter().map(|c| c.text.as_str()).collect::<Vec<_>>()
        ));
    }
    let gs = groups(swift);
    let gr = groups(rust);
    if gs.len() != gr.len() {
        return Some(format!(
            "{name}: グループ数 swift={} rust={}\n  swift: {:?}\n  rust:  {:?}",
            gs.len(),
            gr.len(),
            swift
                .iter()
                .map(|c| (&c.text, f32::from_bits(c.value)))
                .collect::<Vec<_>>(),
            rust.iter()
                .map(|c| (&c.text, f32::from_bits(c.value)))
                .collect::<Vec<_>>()
        ));
    }
    let last = gs.len().saturating_sub(1);
    for (i, (a, b)) in gs.iter().zip(gr.iter()).enumerate() {
        if a.0 != b.0 || a.1.len() != b.1.len() {
            return Some(format!(
                "{name}: グループ{i} 値 swift={} rust={} / 件数 {} vs {}\n  swift: {:?}\n  rust:  {:?}",
                f32::from_bits(a.0),
                f32::from_bits(b.0),
                a.1.len(),
                b.1.len(),
                swift
                    .iter()
                    .map(|c| (&c.text, f32::from_bits(c.value)))
                    .collect::<Vec<_>>(),
                rust.iter()
                    .map(|c| (&c.text, f32::from_bits(c.value)))
                    .collect::<Vec<_>>()
            ));
        }
        if cut && i == last {
            continue;
        }
        let mut ma = a.1.clone();
        let mut mb = b.1.clone();
        ma.sort();
        mb.sort();
        if ma != mb {
            let only_swift: Vec<&String> = ma.iter().filter(|x| !mb.contains(x)).collect();
            let only_rust: Vec<&String> = mb.iter().filter(|x| !ma.contains(x)).collect();
            return Some(format!(
                "{name}: グループ{i}（値 {}）の中身が違う\n  swift のみ {only_swift:?}\n  rust のみ {only_rust:?}",
                f32::from_bits(a.0)
            ));
        }
    }
    None
}

/// Swift 自身が実行ごとに結果を変えるケースの、観測した全ての結果（`api_variants.json`。`main`・`prediction` だけ）。
/// 同点（値が同じ）の並びや、同じ text の候補を 1 つにまとめるときにどれが残るかは、Swift の Dictionary・Set の
/// ハッシュ乱数で実行ごとに変わる（ADR-010、`app-cases/known-ties.md`）。そのため、観測した結果のどれかと
/// 「件数・値の並び・候補の集まり」が一致すればよい（並びと、まとめたときに残るほうは比べない）。
#[derive(Deserialize)]
struct VariantJ {
    main: Vec<Vec<ApiCandJ>>,
    prediction: Vec<Vec<ApiCandJ>>,
}

fn matches_any_variant(variants: &[Vec<ApiCandJ>], rust: &[ApiCandJ]) -> bool {
    let values: Vec<u32> = rust.iter().map(|c| c.value).collect();
    let mut rust_keys: Vec<String> = rust
        .iter()
        .map(|c| serde_json::to_string(c).unwrap_or_default())
        .collect();
    rust_keys.sort();
    variants.iter().any(|v| {
        if v.len() != rust.len() || !v.iter().map(|c| c.value).eq(values.iter().copied()) {
            return false;
        }
        let mut keys: Vec<String> = v
            .iter()
            .map(|c| serde_json::to_string(c).unwrap_or_default())
            .collect();
        keys.sort();
        keys == rust_keys
    })
}

#[test]
fn test_request_candidates_matches_swift() {
    let cases: Vec<ApiCaseJ> = read("api_inputs.json");
    let golden: Vec<ApiResultJ> = read("api_golden.json");
    assert_eq!(cases.len(), golden.len());
    let dictionary = storage("azooKey_dictionary_storage/Dictionary");
    let emoji_file =
        storage("azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E16.0.txt");
    let variants: std::collections::HashMap<String, VariantJ> = read("api_variants.json");
    let mut diffs: Vec<String> = Vec::new();
    let only = std::env::var("APIGOLDEN_ONLY").ok();
    let mut dump: Vec<serde_json::Value> = Vec::new();
    let mut ran = 0_usize;
    for (case, expected) in cases.iter().zip(golden.iter()) {
        assert_eq!(case.id, expected.id);
        if let Some(only) = &only
            && !only.split(',').any(|o| o == case.id)
        {
            continue;
        }
        let runs = run_case(case, &dictionary, &emoji_file);
        if only.is_some() {
            ran += 1;
            dump.push(serde_json::json!({"id": case.id, "runs": runs}));
        }
        if runs.len() != expected.runs.len() {
            diffs.push(format!(
                "{} [{}]: 実行回数 swift={} rust={}",
                case.id,
                case.text,
                expected.runs.len(),
                runs.len()
            ));
            continue;
        }
        for (k, (swift, rust)) in expected.runs.iter().zip(runs.iter()).enumerate() {
            let n_best = usize::try_from(case.n_best).unwrap_or(usize::MAX);
            let checks = [
                compare_list("main", &swift.main, &rust.main, swift.main.len() >= n_best),
                compare_list(
                    "first",
                    &swift.first,
                    &rust.first,
                    swift.first.len() >= n_best,
                ),
                compare_list("prediction", &swift.prediction, &rust.prediction, true),
                compare_list("english", &swift.english, &rust.english, true),
            ];
            let mut checks = checks;
            if let Some(variant) = variants.get(&case.id) {
                // 揺れるケース: main・prediction は観測した結果のどれかに一致すればよい（first・english は揺れない）
                if matches_any_variant(&variant.main, &rust.main) {
                    checks[0] = None;
                }
                if matches_any_variant(&variant.prediction, &rust.prediction) {
                    checks[2] = None;
                }
            }
            for d in checks.into_iter().flatten() {
                diffs.push(format!(
                    "{} [{}] run{k} ({}/{}/{}): {d}",
                    case.id, case.text, case.style, case.ja_pred, case.typo
                ));
            }
        }
    }
    if let Ok(path) = std::env::var("APIGOLDEN_DUMP") {
        fs::write(path, serde_json::to_string(&dump).expect("json")).expect("write dump");
    }
    assert!(
        only.is_none() || ran > 0,
        "APIGOLDEN_ONLY に一致するケースが無い: {only:?}"
    );
    assert!(
        diffs.is_empty(),
        "{} 件が違う（全 {} 件）\n{}",
        diffs.len(),
        cases.len(),
        diffs
            .iter()
            .take(40)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
