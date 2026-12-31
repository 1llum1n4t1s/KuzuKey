//! Swift 6.4.3（Windows）で元の `ConversionAlgorithms`（Kana2Kanji と Core の各 Processing、Prediction）を実辞書で動かして採取した値との照合。
//! `tests/golden/conversion_algorithms.json` は `tools/swift-golden/converter` の `ConverterGolden` が書いたもの。
//! 入力は `tests/golden/conversion_inputs.json`（Swift と共通）。
//!
//! 比べ方:
//! - 候補の一覧は、まず値の降順の安定ソート（`KanaKanjiConverter` が最終的に行う並べ替えと同じ）にし、値が完全に等しい
//!   候補を 1 つのグループにする。グループの並びは順序込み、グループの中は順不同で比べる（同点候補の順は ADR-010 の既知の差）。
//! - 最後（値が最小）のグループは、N_best の切れ目で同点の候補のどれが残るかが Swift の実行ごとに変わりうるので、値と件数だけ比べる。
//! - ラティスのノードは順序を問わない集合で比べる。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。同梱データの読み込みで、失敗したらテストが失敗してよい"
)]
#![expect(
    clippy::indexing_slicing,
    reason = "テストの補助関数。固定の添字で、範囲外ならテストが失敗してよい"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kana_kanji_converter::conversion_algorithms::zenzai::PrefixConstraint;
use kana_kanji_converter::conversion_algorithms::{
    Kana2Kanji, Lattice, LatticeNodeRef, LatticeRange, PredictionType,
};
use kana_kanji_converter::converter_api::{Candidate, CandidateData, ClauseDataUnit};
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::dicdata_store_state::DicdataStoreState;
use kana_kanji_converter::dictionary_management::entry::DicdataElement;
use kana_kanji_converter::input_management::{ComposingCount, ComposingText, InputStyle};
use serde::{Deserialize, Serialize};
use swift_utils::characters;

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq, Debug)]
struct DataJ {
    word: String,
    ruby: String,
    lcid: i64,
    rcid: i64,
    mid: i64,
    value: u32,
}

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq, Debug)]
struct CandJ {
    text: String,
    value: u32,
    composing: String,
    last_mid: i64,
    data: Vec<DataJ>,
}

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq, Debug)]
struct PostJ {
    text: String,
    value: u32,
    kind: String,
    target: Vec<DataJ>,
    data: Vec<DataJ>,
}

#[derive(Deserialize)]
struct InputJ {
    id: String,
    text: String,
    style: String,
}

/// 一覧の要約（Swift 側の `ListJ`）。全件を保存すると 1 GB 近くになるので、件数・値の列のハッシュ・先頭 20 件だけ持つ。
#[derive(Deserialize, Serialize, Clone, Debug)]
struct ListJ<T> {
    count: usize,
    values_hash: String,
    top: Vec<T>,
}

impl<T> Default for ListJ<T> {
    fn default() -> Self {
        Self {
            count: 0,
            values_hash: fnv_values(&[]),
            top: Vec::new(),
        }
    }
}

const TOP_LIMIT: usize = 8;
/// 1 文字ずつの入力の各ステップは先頭 3 件だけ残す（Swift 側と同じ）
const STEP_TOP_LIMIT: usize = 3;

fn fnv_values(values: &[u32]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in values {
        for b in v.to_le_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{h:x}")
}

/// 値の降順（同点は元の順）に並べて要約する。
fn shape<T: Clone>(items: &[T], value: impl Fn(&T) -> u32) -> ListJ<T> {
    let mut sorted: Vec<&T> = items.iter().collect();
    sorted.sort_by(|a, b| {
        f32::from_bits(value(b))
            .partial_cmp(&f32::from_bits(value(a)))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    ListJ {
        count: items.len(),
        values_hash: fnv_values(&sorted.iter().map(|x| value(x)).collect::<Vec<_>>()),
        top: sorted.into_iter().take(TOP_LIMIT).cloned().collect(),
    }
}

fn trimmed<T>(mut list: ListJ<T>, limit: usize) -> ListJ<T> {
    list.top.truncate(limit);
    list
}

fn shape_c(items: &[CandJ]) -> ListJ<CandJ> {
    shape(items, |c| c.value)
}

fn shape_p(items: &[PostJ]) -> ListJ<PostJ> {
    shape(items, |c| c.value)
}

#[derive(Deserialize, Serialize, Default)]
struct RecordJ {
    id: String,
    text: String,
    style: String,
    all: ListJ<CandJ>,
    all_typo: ListJ<CandJ>,
    steps: Vec<ListJ<CandJ>>,
    no_change: ListJ<CandJ>,
    prefix10: ListJ<CandJ>,
    prefix1: ListJ<CandJ>,
    prefix_eos: ListJ<CandJ>,
    incremental: ListJ<CandJ>,
    predict: Vec<ListJ<CandJ>>,
    post: ListJ<PostJ>,
    zero: ListJ<PostJ>,
    complete: ListJ<CandJ>,
    lattice_nodes: ListJ<String>,
}

fn manifest() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn dictionary_url() -> PathBuf {
    manifest().join(
        "../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
    )
}

fn read_json<T: for<'a> Deserialize<'a>>(name: &str) -> T {
    let path = manifest().join("tests/golden").join(name);
    let text = std::fs::read_to_string(&path).expect("golden file");
    serde_json::from_str(&text).expect("golden json")
}

fn data_j(d: &DicdataElement) -> DataJ {
    DataJ {
        word: d.word.clone(),
        ruby: d.ruby.clone(),
        lcid: d.lcid,
        rcid: d.rcid,
        mid: d.mid,
        value: d.value().to_bits(),
    }
}

fn composing_string(c: &ComposingCount) -> String {
    match c {
        ComposingCount::InputCount(n) => format!("i{n}"),
        ComposingCount::SurfaceCount(n) => format!("s{n}"),
        ComposingCount::Composite(l, r) => composing_string(l) + &composing_string(r),
    }
}

fn cand_j(c: &Candidate) -> CandJ {
    CandJ {
        text: c.text.clone(),
        value: c.value.to_bits(),
        composing: composing_string(&c.composing_count),
        last_mid: c.last_mid,
        data: c.data.iter().map(data_j).collect(),
    }
}

fn post_j(
    c: &kana_kanji_converter::conversion_algorithms::PostCompositionPredictionCandidate,
) -> PostJ {
    match &c.prediction_type {
        PredictionType::Additional { data } => PostJ {
            text: c.text.clone(),
            value: c.value.to_bits(),
            kind: "additional".to_owned(),
            target: Vec::new(),
            data: data.iter().map(data_j).collect(),
        },
        PredictionType::Replacement {
            target_data,
            replacement_data,
        } => PostJ {
            text: c.text.clone(),
            value: c.value.to_bits(),
            kind: "replacement".to_owned(),
            target: target_data.iter().map(data_j).collect(),
            data: replacement_data.iter().map(data_j).collect(),
        },
    }
}

fn candidates(kana2kanji: &Kana2Kanji, result: &LatticeNodeRef) -> ListJ<CandJ> {
    let data = result.lock().get_candidate_data();
    let items: Vec<CandJ> = data
        .iter()
        .map(|d| cand_j(&kana2kanji.process_clause_candidate(d)))
        .collect();
    shape_c(&items)
}

fn style_of(style: &str) -> InputStyle {
    if style == "roman" {
        InputStyle::Roman2Kana
    } else {
        InputStyle::Direct
    }
}

fn make_text(text: &str, style: &str) -> ComposingText {
    let mut c = ComposingText::default();
    c.insert_str_at_cursor_position(text, &style_of(style));
    c
}

fn range_string(r: LatticeRange) -> String {
    match r {
        LatticeRange::Input { from, to } => format!("i{from}-{to}"),
        LatticeRange::Surface { from, to } => format!("s{from}-{to}"),
    }
}

fn lattice_strings(l: &Lattice) -> ListJ<String> {
    let mut out = Vec::new();
    for nodes in l.iter() {
        for node in &nodes {
            let n = node.lock();
            out.push(format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                n.data.word,
                n.data.ruby,
                range_string(n.range),
                n.data.value().to_bits(),
                n.data.lcid,
                n.data.rcid,
                n.data.mid
            ));
        }
    }
    out.sort();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for s in &out {
        for b in s.bytes().chain(std::iter::once(0x0a)) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    ListJ {
        count: out.len(),
        values_hash: format!("{h:x}"),
        top: Vec::new(),
    }
}

/// Swift の `ConverterGolden/main.swift` と同じ手順で 1 入力を処理する。
#[expect(
    clippy::too_many_lines,
    reason = "Swift の main.swift と手順を 1 対 1 に並べるため"
)]
fn run_input(
    kana2kanji: &mut Kana2Kanji,
    state: &mut DicdataStoreState,
    input: &InputJ,
) -> RecordJ {
    let mut record = RecordJ {
        id: input.id.clone(),
        text: input.text.clone(),
        style: input.style.clone(),
        ..RecordJ::default()
    };
    let ct = make_text(&input.text, &input.style);
    if ct.input().is_empty() {
        return record;
    }
    let style = style_of(&input.style);
    let all = kana2kanji.kana2lattice_all(&ct, 10, false, None, state);
    record.all = candidates(kana2kanji, &all.0);
    record.lattice_nodes = lattice_strings(&all.1);
    let typo = kana2kanji.kana2lattice_all(&ct, 10, true, None, state);
    record.all_typo = candidates(kana2kanji, &typo.0);

    {
        let chars = characters(&input.text);
        let first = chars[0].as_str();
        let mut current = make_text(first, &input.style);
        let mut previous = current.clone();
        let mut step = kana2kanji.kana2lattice_all(&current, 10, false, None, state);
        record
            .steps
            .push(trimmed(candidates(kana2kanji, &step.0), STEP_TOP_LIMIT));
        for ch in &chars[1..] {
            current.insert_str_at_cursor_position(ch.as_str(), &style);
            let diff = current.difference_suffix(&previous);
            step = kana2kanji.kana2lattice_changed(
                &current,
                10,
                diff,
                (&previous, &step.1),
                false,
                state,
            );
            previous = current.clone();
            record
                .steps
                .push(trimmed(candidates(kana2kanji, &step.0), STEP_TOP_LIMIT));
        }
        let no_change = kana2kanji.kana2lattice_no_change(10, (&previous, &step.1));
        record.no_change = candidates(kana2kanji, &no_change.0);
    }

    let top_data = all.0.lock().get_candidate_data();
    let Some(top) = top_data.first() else {
        return record;
    };
    let top_candidate = kana2kanji.process_clause_candidate(top);

    {
        let top_chars = characters(&top_candidate.text);
        let half: String = top_chars
            .iter()
            .take(1.max(top_chars.len() / 2))
            .map(swift_utils::Character::as_str)
            .collect();
        let c10 = PrefixConstraint::new(half.as_bytes().to_vec(), false, false, None);
        let r = kana2kanji.kana2lattice_all_with_prefix_constraint(&ct, 10, &c10, None, state);
        record.prefix10 = candidates(kana2kanji, &r.0);
        let r = kana2kanji.kana2lattice_all_with_prefix_constraint(&ct, 1, &c10, None, state);
        record.prefix1 = candidates(kana2kanji, &r.0);
        let ceos = PrefixConstraint::new(top_candidate.text.as_bytes().to_vec(), true, false, None);
        let r = kana2kanji.kana2lattice_all_with_prefix_constraint(&ct, 10, &ceos, None, state);
        record.prefix_eos = candidates(kana2kanji, &r.0);
    }

    {
        let chars = characters(&input.text);
        if chars.len() >= 2 {
            let prev_str: String = chars[..chars.len() - 1]
                .iter()
                .map(swift_utils::Character::as_str)
                .collect();
            let prev_text = make_text(&prev_str, &input.style);
            let prev = kana2kanji.kana2lattice_all(&prev_text, 10, false, None, state);
            let built = kana2kanji.build_lattice_with_incremental_cache(
                &ct,
                ct.input().len(),
                characters(ct.convert_target()).len(),
                Some((&prev_text, &prev.1)),
                state,
            );
            let r = kana2kanji.kana2lattice_all(&ct, 10, false, Some(built), state);
            record.incremental = candidates(kana2kanji, &r.0);
        }
    }

    {
        let mut prepart = top.clone();
        let mut lastpart: Option<(ClauseDataUnit, f32)> = None;
        let mut count = 0;
        loop {
            if count == 2 || prepart.is_empty() {
                break;
            }
            if let Some(old) = lastpart.clone() {
                let (last_unit, last_value) = prepart.clauses.pop().expect("non-empty");
                let mut new_unit = last_unit;
                new_unit.merge(&old.0);
                let new_value = last_value + old.1;
                let predictions =
                    kana2kanji.get_prediction_candidates(&ct, &prepart, &new_unit, 5, state);
                lastpart = Some((new_unit, new_value));
                if !predictions.is_empty() {
                    let items: Vec<CandJ> = predictions.iter().map(cand_j).collect();
                    record.predict.push(shape_c(&items));
                    count += 1;
                }
            } else {
                lastpart = prepart.clauses.pop();
                let clause = &lastpart.as_ref().expect("popped").0;
                let predictions =
                    kana2kanji.get_prediction_candidates(&ct, &prepart, clause, 5, state);
                if !predictions.is_empty() {
                    let items: Vec<CandJ> = predictions.iter().map(cand_j).collect();
                    record.predict.push(shape_c(&items));
                    count += 1;
                }
            }
        }
        if !prepart.is_empty()
            && let Some(lastpart) = lastpart
        {
            let mut full_clause = prepart.clauses[0].0.clone();
            for unit in &prepart.clauses[1..] {
                full_clause.merge(&unit.0);
            }
            full_clause.merge(&lastpart.0);
            let empty = CandidateData::new(Vec::new(), Vec::new());
            let predictions =
                kana2kanji.get_prediction_candidates(&ct, &empty, &full_clause, 5, state);
            let items: Vec<CandJ> = predictions.iter().map(cand_j).collect();
            record.predict.push(shape_c(&items));
        }
    }

    let post: Vec<PostJ> = kana2kanji
        .get_post_composition_prediction_candidates(&top_candidate, 15, state)
        .iter()
        .map(post_j)
        .collect();
    record.post = shape_p(&post);
    let zero: Vec<PostJ> = kana2kanji
        .get_zero_hint_prediction_candidates(std::slice::from_ref(&top_candidate), 10)
        .iter()
        .map(post_j)
        .collect();
    record.zero = shape_p(&zero);

    if top.clauses.len() >= 2 {
        let first = top.clauses[0].clone();
        let mut count = 0;
        let mut s = String::new();
        let prestring = first.0.text.clone();
        while swift_utils::nfc(&s) != swift_utils::nfc(&prestring) && count < top.data.len() {
            s.push_str(&top.data[count].word);
            count += 1;
        }
        if swift_utils::nfc(&s) == swift_utils::nfc(&prestring) {
            let first_data = CandidateData::new(vec![first], top.data[..count].to_vec());
            let completed = kana2kanji.process_clause_candidate(&first_data);
            let mut rest = ct.clone();
            rest.prefix_complete(&completed.composing_count);
            if !rest.input().is_empty() {
                let r = kana2kanji.kana2lattice_after_complete(
                    &rest,
                    &completed,
                    10,
                    (&ct, &all.1),
                    false,
                );
                record.complete = candidates(kana2kanji, &r.0);
            }
        }
    }
    record
}

/// 一覧の比較。差があれば説明を返す。件数・値の列のハッシュは厳密に、先頭 20 件は値のグループごとに比べる。
fn compare_list<T: Clone + Serialize>(
    swift: &ListJ<T>,
    rust: &ListJ<T>,
    value: impl Fn(&T) -> u32 + Copy,
    n_best: Option<usize>,
) -> Option<String> {
    if swift.count != rust.count {
        return Some(format!("件数 swift={} rust={}", swift.count, rust.count));
    }
    if swift.values_hash != rust.values_hash {
        return Some("値の列が違う".to_owned());
    }
    let group = |v: &[T]| -> Vec<(u32, Vec<String>)> {
        let mut out: Vec<(u32, Vec<String>)> = Vec::new();
        for item in v {
            let key = serde_json::to_string(item).expect("serialize");
            match out.last_mut() {
                Some((val, members)) if *val == value(item) => members.push(key),
                _ => out.push((value(item), vec![key])),
            }
        }
        out
    };
    let gs = group(&swift.top);
    let gr = group(&rust.top);
    if gs.len() != gr.len() {
        return Some(format!("グループ数 swift={} rust={}", gs.len(), gr.len()));
    }
    let truncated = swift.count > swift.top.len() || n_best.is_some_and(|n| swift.count >= n);
    let last = gs.len().saturating_sub(1);
    for (i, (a, b)) in gs.iter().zip(gr.iter()).enumerate() {
        if a.0 != b.0 || a.1.len() != b.1.len() {
            return Some(format!(
                "グループ{i} 値 swift={} rust={} / 件数 {} vs {}",
                f32::from_bits(a.0),
                f32::from_bits(b.0),
                a.1.len(),
                b.1.len()
            ));
        }
        if truncated && i == last {
            continue;
        }
        let mut ma = a.1.clone();
        let mut mb = b.1.clone();
        ma.sort();
        mb.sort();
        if ma != mb {
            let diff_a: Vec<&String> = ma.iter().filter(|x| !mb.contains(x)).collect();
            let diff_b: Vec<&String> = mb.iter().filter(|x| !ma.contains(x)).collect();
            return Some(format!(
                "グループ{i}（値 {}）の中身が違う\n  swift のみ {diff_a:?}\n  rust のみ {diff_b:?}",
                f32::from_bits(a.0)
            ));
        }
    }
    None
}

fn cand_value(c: &CandJ) -> u32 {
    c.value
}

fn post_value(c: &PostJ) -> u32 {
    c.value
}

fn compare_record(swift: &RecordJ, rust: &RecordJ) -> Vec<String> {
    let mut diffs = Vec::new();
    let mut check = |name: &str, d: Option<String>| {
        if let Some(d) = d {
            diffs.push(format!("{} [{}] {name}: {d}", swift.id, swift.text));
        }
    };
    check("all", compare_list(&swift.all, &rust.all, cand_value, None));
    check(
        "all_typo",
        compare_list(&swift.all_typo, &rust.all_typo, cand_value, None),
    );
    let long = swift.steps.len() > 20;
    let whole = |swift_list: &ListJ<CandJ>, rust_list: &ListJ<CandJ>, all: &ListJ<CandJ>| {
        compare_list(swift_list, rust_list, cand_value, None)
            .filter(|_| !long || compare_list(all, rust_list, cand_value, None).is_some())
    };
    if swift.steps.len() != rust.steps.len() {
        check("steps", Some("ステップ数".to_owned()));
    } else {
        let all = trimmed(swift.all.clone(), STEP_TOP_LIMIT);
        let last = swift.steps.len().saturating_sub(1);
        for (i, (a, b)) in swift.steps.iter().zip(&rust.steps).enumerate() {
            let difference = if i == last {
                whole(a, b, &all)
            } else {
                compare_list(a, b, cand_value, None)
            };
            check(&format!("steps[{i}]"), difference);
        }
    }
    check(
        "no_change",
        whole(&swift.no_change, &rust.no_change, &swift.all),
    );
    check(
        "prefix10",
        compare_list(&swift.prefix10, &rust.prefix10, cand_value, None),
    );
    check(
        "prefix1",
        compare_list(&swift.prefix1, &rust.prefix1, cand_value, None),
    );
    check(
        "prefix_eos",
        compare_list(&swift.prefix_eos, &rust.prefix_eos, cand_value, None),
    );
    check(
        "incremental",
        compare_list(&swift.incremental, &rust.incremental, cand_value, None),
    );
    if swift.predict.len() != rust.predict.len() {
        check("predict", Some("呼び出し数".to_owned()));
    } else {
        for (i, (a, b)) in swift.predict.iter().zip(&rust.predict).enumerate() {
            check(
                &format!("predict[{i}]"),
                compare_list(a, b, cand_value, Some(5)),
            );
        }
    }
    check(
        "post",
        compare_list(&swift.post, &rust.post, post_value, Some(15)),
    );
    check(
        "zero",
        compare_list(&swift.zero, &rust.zero, post_value, Some(10)),
    );
    check(
        "complete",
        compare_list(&swift.complete, &rust.complete, cand_value, None),
    );
    if swift.lattice_nodes.count != rust.lattice_nodes.count
        || swift.lattice_nodes.values_hash != rust.lattice_nodes.values_hash
    {
        check(
            "lattice_nodes",
            Some(format!(
                "件数 swift={} rust={}",
                swift.lattice_nodes.count, rust.lattice_nodes.count
            )),
        );
    }
    diffs
}

#[test]
fn conversion_algorithms_match_swift() {
    let inputs: Vec<InputJ> = read_json("conversion_inputs.json");
    let golden: Vec<RecordJ> = read_json("conversion_algorithms.json");
    assert_eq!(inputs.len(), golden.len());
    let dictionary: &Path = &dictionary_url();
    let mut kana2kanji = Kana2Kanji::new(DicdataStore::new(dictionary, false));
    let mut state = DicdataStoreState::new(dictionary);
    let mut diffs: Vec<String> = Vec::new();
    let mut per_field: BTreeMap<String, usize> = BTreeMap::new();
    for (input, swift) in inputs.iter().zip(&golden) {
        assert_eq!(input.id, swift.id);
        let rust = run_input(&mut kana2kanji, &mut state, input);
        for d in compare_record(swift, &rust) {
            let field = d.split(' ').nth(2).unwrap_or("").to_owned();
            *per_field.entry(field).or_insert(0) += 1;
            diffs.push(d);
        }
    }
    let shown: Vec<&String> = diffs.iter().take(30).collect();
    assert!(
        diffs.is_empty(),
        "{} 件の差（{per_field:?}）。先頭 30 件:\n{}",
        diffs.len(),
        shown
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    );
}
