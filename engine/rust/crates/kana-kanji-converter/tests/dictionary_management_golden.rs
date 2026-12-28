//! Swift 6.4.3（Windows）で元の LearningMemory・DicdataStore の静的な部分・JapaneseNumber を動かして採取した値との照合。
//! `tests/golden/memory.json`・`tests/golden/dicdata.json` は `tools/swift-golden` の `memory`・`dicdata` モードが書いたもの。
//!
//! - `memory.json`: 学習のファイル形式（`memory.louds`・`memory.loudschars2`・`memory.memorymetadata`・`memory{N}.loudstxt3`、
//!   一時の `.2`・`.pause`）の往復。41 通りの操作列を Rust で実行して、1 操作ごとに
//!   フォルダーの全ファイルがバイト単位で Swift と同じか、読み戻した状態が同じかを確かめる（Swift が書いたものと Rust が書いたものが同一）。
//!   さらに「tail」の直前に Swift が書いたファイルをそのまま置いて tail を Rust で実行し、Swift の結果と同じになることを確かめる
//!   （Rust が Swift のファイルを読める）。逆向き（Swift が Rust のファイルを読める）は、Rust が書いた tail 直前のファイルが
//!   Swift のものとバイト単位で同一であることと、`memory-cross` モードの実行（README 参照）で確かめる。
//! - `dicdata.json`: 品詞IDの表・数字の綴り・全角半角の表・JapaneseNumber。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。同梱データ・一時フォルダーの操作で、失敗したらテストが失敗してよい"
)]
#![expect(
    clippy::indexing_slicing,
    reason = "テストの補助関数。固定の入力の切り出しで、範囲外ならテストが失敗してよい"
)]
#![expect(
    clippy::panic,
    reason = "テストの補助関数。シナリオの作り間違いはテストの失敗として扱う"
)]

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use kana_kanji_converter::dictionary_management::data_structure::{DictionaryBuilder, Louds};
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use kana_kanji_converter::dictionary_management::learning_memory::{
    Clock, LearningConfig, LearningManager, LongTermLearningMemory,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::dictionary_management::spell_out::spell_out;
use serde::Deserialize;
use swift_utils::{characters, nfc};

// MARK: - 補助

fn engine_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn dictionary_mock() -> PathBuf {
    engine_dir().join("Tests/KanaKanjiConverterModuleTests/DictionaryMock")
}

fn golden(name: &str) -> String {
    fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/golden")
            .join(name),
    )
    .expect("read golden")
}

struct Fnv(u64);

impl Fnv {
    const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn add(&mut self, byte: u8) {
        self.0 ^= u64::from(byte);
        self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
    }

    fn hex(&self) -> String {
        format!("{:016x}", self.0)
    }
}

fn fnv_of(data: &[u8]) -> String {
    let mut h = Fnv::new();
    for &b in data {
        h.add(b);
    }
    h.hex()
}

const BASE64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(data: &[u8]) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(char::from(BASE64_TABLE[(n >> 18) as usize & 63]));
        out.push(char::from(BASE64_TABLE[(n >> 12) as usize & 63]));
        out.push(if chunk.len() > 1 {
            char::from(BASE64_TABLE[(n >> 6) as usize & 63])
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            char::from(BASE64_TABLE[n as usize & 63])
        } else {
            '='
        });
    }
    out
}

fn unbase64(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buffer = 0_u32;
    let mut bits = 0;
    for c in text.bytes() {
        if c == b'=' {
            break;
        }
        let value = BASE64_TABLE
            .iter()
            .position(|&t| t == c)
            .expect("base64 character") as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    out
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// 一時フォルダー（Drop で消す）。
struct TmpDir(PathBuf);

impl TmpDir {
    fn new(name: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("AzooKeyGolden-{name}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create tmp dir");
        Self(path)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// MARK: - memory.json の形

#[derive(Deserialize, Clone)]
struct MElement {
    word: String,
    ruby: String,
    lcid: i64,
    rcid: i64,
    mid: i64,
    value: u32,
}

#[derive(Deserialize, Clone)]
struct MOp {
    op: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    max: Option<i64>,
    dir: Option<String>,
    #[serde(rename = "noURL")]
    no_url: Option<bool>,
    day: Option<i64>,
    data: Option<Vec<MElement>>,
    part: Option<Vec<MElement>>,
    name: Option<String>,
    from: Option<String>,
    b64: Option<String>,
    length: Option<usize>,
    times: Option<usize>,
}

#[derive(Deserialize, PartialEq, Debug, Clone)]
struct MFile {
    name: String,
    size: usize,
    fnv: String,
    b64: Option<String>,
}

#[derive(Deserialize, PartialEq, Debug, Clone)]
struct MEntry {
    word: String,
    ruby: String,
    lcid: i64,
    rcid: i64,
    mid: i64,
    value: u32,
    adjust: u32,
    metadata: u32,
}

#[derive(Deserialize, PartialEq, Debug, Clone)]
struct MLookup {
    ruby: String,
    found: bool,
    entries: Vec<MEntry>,
}

#[derive(Deserialize, PartialEq, Debug, Clone)]
struct MStep {
    op: usize,
    result: Option<bool>,
    files: Vec<MFile>,
    collapsed: bool,
    enabled: bool,
    probes: Vec<String>,
    memory: Vec<MLookup>,
    temp: Vec<MLookup>,
}

#[derive(Deserialize, Clone)]
struct MFileFull {
    name: String,
    b64: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MScenario {
    name: String,
    ops: Vec<MOp>,
    tail_start: usize,
    tail_dir: String,
    tail_files: Vec<MFileFull>,
    steps: Vec<MStep>,
}

// MARK: - 実行

const BASE_DAY: i64 = 20000;

fn clock_seconds(day: i64) -> f64 {
    ((day + 19000) * 86400 + 3600) as f64
}

struct MemoryRunner {
    dictionary_url: PathBuf,
    base: TmpDir,
    manager: LearningManager,
    clock: Arc<AtomicU64>,
    cur_dir: String,
    op_rubies: HashSet<String>,
}

impl MemoryRunner {
    fn new(name: &str, dictionary_url: &Path) -> Self {
        let base = TmpDir::new(name);
        fs::create_dir_all(base.0.join("mem")).expect("create mem");
        let clock = Arc::new(AtomicU64::new(clock_seconds(BASE_DAY).to_bits()));
        let manager = LearningManager::with_clock(dictionary_url, Self::clock_of(&clock));
        Self {
            dictionary_url: dictionary_url.to_path_buf(),
            base,
            manager,
            clock,
            cur_dir: "mem".to_string(),
            op_rubies: HashSet::new(),
        }
    }

    fn clock_of(clock: &Arc<AtomicU64>) -> Clock {
        let clock = Arc::clone(clock);
        Arc::new(move || f64::from_bits(clock.load(Ordering::SeqCst)))
    }

    fn url(&self, dir: Option<&str>) -> PathBuf {
        self.base.0.join(dir.unwrap_or("mem"))
    }

    fn elements(list: Option<&Vec<MElement>>) -> Vec<DicdataElement> {
        list.map(|list| {
            list.iter()
                .map(|e| {
                    DicdataElement::new(
                        e.word.clone(),
                        e.ruby.clone(),
                        e.lcid,
                        e.rcid,
                        e.mid,
                        f32::from_bits(e.value),
                        0.0,
                        DicdataElementMetadata::EMPTY,
                    )
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// 1 操作を実行する。戻り値は `save`・`config` の結果。
    fn run(&mut self, op: &MOp) -> Option<bool> {
        match op.op.as_str() {
            "clock" => {
                self.clock.store(
                    clock_seconds(op.day.unwrap_or(0)).to_bits(),
                    Ordering::SeqCst,
                );
                None
            }
            "restart" => {
                self.manager =
                    LearningManager::with_clock(&self.dictionary_url, Self::clock_of(&self.clock));
                self.op_rubies.clear();
                None
            }
            "config" => {
                let learning_type = match op.kind.as_deref().unwrap_or("inputAndOutput") {
                    "onlyOutput" => LearningType::OnlyOutput,
                    "nothing" => LearningType::Nothing,
                    _ => LearningType::InputAndOutput,
                };
                self.cur_dir = op.dir.clone().unwrap_or_else(|| "mem".to_string());
                let memory_url = if op.no_url.unwrap_or(false) {
                    None
                } else {
                    Some(self.url(op.dir.as_deref()))
                };
                Some(self.manager.update_config(LearningConfig {
                    learning_type,
                    max_memory_count: op.max.unwrap_or(0),
                    memory_url,
                }))
            }
            "update" => {
                let data = Self::elements(op.data.as_ref());
                self.op_rubies.extend(data.iter().map(|e| e.ruby.clone()));
                for _ in 0..op.times.unwrap_or(1) {
                    self.manager.update(&data);
                }
                None
            }
            "updateEach" => {
                let data = Self::elements(op.data.as_ref());
                self.op_rubies.extend(data.iter().map(|e| e.ruby.clone()));
                for element in data {
                    self.manager.update(&[element]);
                }
                None
            }
            "updatePart" => {
                let data = Self::elements(op.data.as_ref());
                let part = Self::elements(op.part.as_ref());
                self.op_rubies.extend(data.iter().map(|e| e.ruby.clone()));
                self.op_rubies.extend(part.iter().map(|e| e.ruby.clone()));
                self.manager.update_with_part(&data, &part);
                None
            }
            // 本家の `save()` は、失敗しても保存を試みたら true
            "save" => Some(!matches!(self.manager.save(), Ok(false))),
            "forget" => {
                let _ = self
                    .manager
                    .forget_memory(&Self::elements(op.data.as_ref()));
                None
            }
            "reset" => {
                let _ = self.manager.reset_memory();
                None
            }
            "mkdir" => {
                fs::create_dir_all(self.url(op.dir.as_deref())).expect("mkdir");
                None
            }
            "writeFile" => {
                let target = self
                    .url(op.dir.as_deref())
                    .join(op.name.as_deref().expect("name"));
                fs::write(target, unbase64(op.b64.as_deref().unwrap_or(""))).expect("writeFile");
                None
            }
            "appendFile" => {
                let target = self
                    .url(op.dir.as_deref())
                    .join(op.name.as_deref().expect("name"));
                let mut data = fs::read(&target).expect("read");
                data.extend(unbase64(op.b64.as_deref().unwrap_or("")));
                fs::write(target, data).expect("appendFile");
                None
            }
            "truncateFile" => {
                let target = self
                    .url(op.dir.as_deref())
                    .join(op.name.as_deref().expect("name"));
                let data = fs::read(&target).expect("read");
                let length = op.length.expect("length").min(data.len());
                fs::write(target, &data[..length]).expect("truncateFile");
                None
            }
            "deleteFile" => {
                fs::remove_file(
                    self.url(op.dir.as_deref())
                        .join(op.name.as_deref().expect("name")),
                )
                .expect("deleteFile");
                None
            }
            "copyFile" => {
                let dir = self.url(op.dir.as_deref());
                let to = dir.join(op.name.as_deref().expect("name"));
                let _ = fs::remove_file(&to);
                fs::copy(dir.join(op.from.as_deref().expect("from")), &to).expect("copyFile");
                None
            }
            other => panic!("unknown op {other}"),
        }
    }

    /// 学習フォルダーの全ファイル（名前の UTF-8 順）。
    fn list_files(&self) -> Vec<(String, Vec<u8>)> {
        let dir = self.url(Some(&self.cur_dir));
        let mut names: Vec<String> = fs::read_dir(&dir)
            .map(|entries| {
                entries
                    .filter_map(|entry| entry.ok())
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        names
            .into_iter()
            .filter_map(|name| {
                let data = fs::read(dir.join(&name)).ok()?;
                Some((name, data))
            })
            .collect()
    }

    fn stored_rubies(&self) -> Vec<String> {
        let dir = self.url(Some(&self.cur_dir));
        let mut rubies = Vec::new();
        let mut shard = 0;
        while let Ok(data) = fs::read(dir.join(format!("memory{shard}.loudstxt3"))) {
            if let Some(count) = Louds::loudstxt3_entry_count(&data) {
                let indices: Vec<i64> = (0..count as i64).collect();
                for element in Louds::parse_loudstxt3_binary(&data, &indices) {
                    rubies.push(element.ruby);
                }
            }
            shard += 1;
        }
        rubies
    }

    fn entry(e: &DicdataElement) -> MEntry {
        MEntry {
            word: e.word.clone(),
            ruby: e.ruby.clone(),
            lcid: e.lcid,
            rcid: e.rcid,
            mid: e.mid,
            value: e.base_value.to_bits(),
            adjust: e.adjust.to_bits(),
            metadata: e.metadata.raw_value(),
        }
    }

    fn step(&self, index: usize, result: Option<bool>) -> MStep {
        let files: Vec<MFile> = self
            .list_files()
            .into_iter()
            .map(|(name, data)| MFile {
                name,
                size: data.len(),
                fnv: fnv_of(&data),
                b64: (data.len() <= 128).then(|| base64(&data)),
            })
            .collect();
        let mut set: HashSet<String> = self.op_rubies.clone();
        set.extend(self.stored_rubies());
        let mut probes: Vec<String> = set.into_iter().collect();
        probes.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        probes.truncate(60);
        let dir = self.url(Some(&self.cur_dir));
        let louds = Louds::load_memory(&dir);
        let mut memory = Vec::new();
        let mut temp = Vec::new();
        for ruby in &probes {
            let ids: Vec<u8> = characters(ruby)
                .iter()
                .map(|c| self.manager.char2_u8.get(c).copied().unwrap_or(u8::MAX))
                .collect();
            if let Some(index) = louds.as_ref().and_then(|l| l.search_node_index(&ids)) {
                let data = Louds::get_memory_data_for_loudstxt3(
                    &format!("memory{}", index >> DictionaryBuilder::SHARD_SHIFT),
                    &[(index & DictionaryBuilder::LOCAL_MASK) as i64],
                    None,
                    &dir,
                );
                memory.push(MLookup {
                    ruby: ruby.clone(),
                    found: true,
                    entries: data.iter().map(Self::entry).collect(),
                });
            } else {
                memory.push(MLookup {
                    ruby: ruby.clone(),
                    found: false,
                    entries: Vec::new(),
                });
            }
            let t = self.manager.temporary_perfect_match(&ids);
            temp.push(MLookup {
                ruby: ruby.clone(),
                found: !t.is_empty(),
                entries: t.iter().map(Self::entry).collect(),
            });
        }
        let collapsed = self
            .manager
            .config()
            .memory_url
            .as_deref()
            .is_some_and(LongTermLearningMemory::memory_collapsed);
        MStep {
            op: index,
            result,
            files,
            collapsed,
            enabled: self.manager.enabled(),
            probes,
            memory,
            temp,
        }
    }
}

fn load_scenarios() -> Vec<MScenario> {
    serde_json::from_str(&golden("memory.json")).expect("parse memory.json")
}

fn assert_step(scenario: &str, expected: &MStep, actual: &MStep) {
    let op = expected.op;
    assert_eq!(expected.result, actual.result, "{scenario} op {op}: result");
    assert_eq!(expected.files, actual.files, "{scenario} op {op}: files");
    assert_eq!(
        expected.collapsed, actual.collapsed,
        "{scenario} op {op}: collapsed"
    );
    assert_eq!(
        expected.enabled, actual.enabled,
        "{scenario} op {op}: enabled"
    );
    assert_eq!(expected.probes, actual.probes, "{scenario} op {op}: probes");
    assert_eq!(expected.memory, actual.memory, "{scenario} op {op}: memory");
    assert_eq!(expected.temp, actual.temp, "{scenario} op {op}: temp");
}

// MARK: - テスト

/// (a) 同じ操作列で、Rust が書くファイルが Swift とバイト単位で同じ（41 通り、全操作）。
#[test]
fn memory_golden_replay_writes_identical_files() {
    let scenarios = load_scenarios();
    assert_eq!(scenarios.len(), 41);
    let mut steps_total = 0;
    for scenario in &scenarios {
        let mut runner = MemoryRunner::new(&scenario.name, &dictionary_mock());
        let mut tail_files: Vec<(String, String)> = Vec::new();
        // 時計が過去へ戻るシナリオは、op 5 の保存から本家と違う（ADR-059）。その手前で打ち切り、
        // tail のファイルも照合しない
        let cut = (scenario.name == "clock-backwards").then_some(5);
        for (index, op) in scenario.ops.iter().enumerate() {
            if Some(index) == cut {
                break;
            }
            if index == scenario.tail_start {
                tail_files = runner
                    .list_files()
                    .into_iter()
                    .map(|(name, data)| (name, base64(&data)))
                    .collect();
            }
            let result = runner.run(op);
            let step = runner.step(index, result);
            assert_step(&scenario.name, &scenario.steps[index], &step);
            steps_total += 1;
        }
        // tail の直前に Rust が書いていたファイル全体が Swift のものと同一（Swift に読ませるファイルの照合）
        let expected: Vec<(String, String)> = scenario
            .tail_files
            .iter()
            .map(|f| (f.name.clone(), f.b64.clone()))
            .collect();
        if cut.is_none() {
            assert_eq!(
                expected, tail_files,
                "{}: tail 直前のファイル",
                scenario.name
            );
        }
        assert_eq!(scenario.steps.len(), scenario.ops.len());
    }
    assert!(steps_total > 700, "steps={steps_total}");
}

/// (b) Swift が書いたファイルを Rust が読んで、同じ状態に達する（tail を Swift のファイルから実行）。
#[test]
fn memory_golden_rust_reads_files_written_by_swift() {
    let scenarios = load_scenarios();
    for scenario in &scenarios {
        let mut runner = MemoryRunner::new(&format!("{}-tail", scenario.name), &dictionary_mock());
        let dir = runner.url(Some(&scenario.tail_dir));
        fs::create_dir_all(&dir).expect("create tail dir");
        runner.cur_dir.clone_from(&scenario.tail_dir);
        for file in &scenario.tail_files {
            fs::write(dir.join(&file.name), unbase64(&file.b64)).expect("write tail file");
        }
        for index in scenario.tail_start..scenario.ops.len() {
            let result = runner.run(&scenario.ops[index]);
            let step = runner.step(index, result);
            assert_step(&scenario.name, &scenario.steps[index], &step);
        }
    }
}

#[derive(Deserialize)]
struct SpellOut {
    s: String,
    n: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JapaneseNumberCase {
    head: String,
    words: Vec<String>,
    values: Vec<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DicdataGolden {
    spell_out: Vec<SpellOut>,
    fullwidth_from: Vec<String>,
    fullwidth_to: Vec<String>,
    word_types: Vec<u8>,
    penalty_ratio: Vec<u32>,
    prediction_usable: Vec<bool>,
    need_w_value_memory: Vec<bool>,
    #[serde(rename = "includeMMHash")]
    include_mm_hash: String,
    #[serde(rename = "includeMMTrueCount")]
    include_mm_true_count: usize,
    is_clause_hash: String,
    is_clause_true_count: usize,
    japanese_number: Vec<JapaneseNumberCase>,
    numeric_ranges: Vec<[u32; 2]>,
}

fn dicdata_golden() -> DicdataGolden {
    serde_json::from_str(&golden("dicdata.json")).expect("parse dicdata.json")
}

#[test]
fn dicdata_golden_spell_out() {
    let golden = dicdata_golden();
    assert!(golden.spell_out.len() > 17000);
    for case in &golden.spell_out {
        assert_eq!(
            spell_out(case.n).as_deref(),
            Some(case.s.as_str()),
            "{}",
            case.n
        );
    }
}

#[test]
fn dicdata_golden_static_tables() {
    let golden = dicdata_golden();
    assert_eq!(DicdataStore::word_types(), golden.word_types.as_slice());
    let ratio: Vec<u32> = DicdataStore::penalty_ratio()
        .iter()
        .map(|r| r.to_bits())
        .collect();
    assert_eq!(ratio, golden.penalty_ratio);
    assert_eq!(
        DicdataStore::prediction_usable(),
        golden.prediction_usable.as_slice()
    );
    let element = |lcid: i64, rcid: i64| {
        DicdataElement::new(
            "a",
            "a",
            lcid,
            rcid,
            501,
            -1.0,
            0.0,
            DicdataElementMetadata::EMPTY,
        )
    };
    let need_w: Vec<bool> = (0..=1319)
        .map(|i| DicdataStore::need_w_value_memory(&element(i, i)))
        .collect();
    assert_eq!(need_w, golden.need_w_value_memory);
    let mut mm_hash = Fnv::new();
    let mut mm_count = 0;
    let mut clause_hash = Fnv::new();
    let mut clause_count = 0;
    for l in 0..=1319 {
        for r in 0..=1319 {
            let mm = DicdataStore::include_mm_value_calculation(&element(l, r));
            mm_hash.add(u8::from(mm));
            mm_count += usize::from(mm);
            let clause = DicdataStore::is_clause(l, r);
            clause_hash.add(u8::from(clause));
            clause_count += usize::from(clause);
        }
    }
    assert_eq!(mm_hash.hex(), golden.include_mm_hash);
    assert_eq!(mm_count, golden.include_mm_true_count);
    assert_eq!(clause_hash.hex(), golden.is_clause_hash);
    assert_eq!(clause_count, golden.is_clause_true_count);
}

/// 全角・半角の表は、実測した変換結果を 1 文字ずつ対応させたもの（`getWiseDicdata` の記号変換で見える）。
#[test]
fn dicdata_golden_width_conversion_through_wise_dicdata() {
    let golden = dicdata_golden();
    assert_eq!(golden.fullwidth_from.len(), golden.fullwidth_to.len());
    let dir = TmpDir::new("width");
    let store = DicdataStore::new(dir.0.as_path(), false);
    for (from, to) in golden.fullwidth_from.iter().zip(&golden.fullwidth_to) {
        let chars = characters(from);
        let result = store.get_wise_dicdata(
            from,
            0..1,
            &chars,
            kana_kanji_converter::converter_api::KeyboardLanguage::JaJP,
        );
        if nfc(from) != nfc(to) {
            assert!(
                result
                    .iter()
                    .any(|e| nfc(&e.word) == nfc(to) && e.ruby == *from),
                "{from} -> {to}"
            );
        }
    }
}

#[test]
fn dicdata_golden_japanese_number() {
    let golden = dicdata_golden();
    let dir = TmpDir::new("japanese-number");
    let store = DicdataStore::new(dir.0.as_path(), false);
    assert!(golden.japanese_number.len() > 20000);
    for case in &golden.japanese_number {
        let result = store.get_japanese_number_dicdata(&case.head);
        let words: Vec<String> = result.iter().map(|e| e.word.clone()).collect();
        let values: Vec<u32> = result.iter().map(|e| e.base_value.to_bits()).collect();
        assert_eq!(words, case.words, "head={}", case.head);
        assert_eq!(values, case.values, "head={}", case.head);
    }
}

#[test]
fn dicdata_golden_character_is_number() {
    // `Character.isNumber`（先頭のスカラーの numericType）の範囲表は、Swift が返した範囲そのもの。
    // 範囲が昇順・重なりなしで、`getWiseDicdata` の直前・直後の数字判定に使われることを確かめる。
    let golden = dicdata_golden();
    assert!(!golden.numeric_ranges.is_empty());
    let mut previous_end = None;
    for [from, to] in &golden.numeric_ranges {
        assert!(from <= to);
        if let Some(end) = previous_end {
            assert!(*from > end);
        }
        previous_end = Some(*to);
    }
    let dir = TmpDir::new("is-number");
    let store = DicdataStore::new(dir.0.as_path(), false);
    let mut samples: Vec<char> = Vec::new();
    for [from, to] in &golden.numeric_ranges {
        samples.extend(char::from_u32(*from));
        samples.extend(char::from_u32(*to));
        // 範囲のすぐ外
        samples.extend(char::from_u32(from.saturating_sub(1)));
        samples.extend(char::from_u32(to + 1));
    }
    let in_ranges = |c: char| {
        golden
            .numeric_ranges
            .iter()
            .any(|[from, to]| *from <= u32::from(c) && u32::from(c) <= *to)
    };
    for c in samples {
        // 直前が数字なら、数の候補（`Int(convertTarget)` による漢数字「一」）は付かない。
        let text = format!("{c}1");
        let chars = characters(&text);
        if chars.len() != 2 {
            continue;
        }
        let result = store.get_wise_dicdata(
            "1",
            1..2,
            &chars,
            kana_kanji_converter::converter_api::KeyboardLanguage::JaJP,
        );
        let number_value_added = result.iter().any(|e| e.word == "一");
        assert_eq!(!number_value_added, in_ranges(c), "U+{:04X}", u32::from(c));
    }
}
