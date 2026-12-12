//! Swift 6.4.3（Windows）で元の DataStructure（LOUDS・DictionaryBuilder）を動かして採取した値との照合。
//! `tests/golden/dictionary.json` は `tools/swift-golden` の `dictionary` モードが書いたもの。
//!
//! - 合成した入力を DictionaryBuilder に通したファイルが、Swift のものとバイト単位で同じか。
//! - 実辞書（`azooKey_dictionary_storage/Dictionary`）の全ファイルを読み戻して作り直したファイルが、
//!   Swift のものとバイト単位で同じか。
//! - 実辞書の全ファイル（LOUDS・loudstxt3）を引いた結果（子の範囲・完全一致・前方一致・解析した全項目）が
//!   Swift のハッシュと一致するか。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。同梱データ・一時フォルダーの操作で、失敗したらテストが失敗してよい"
)]
#![expect(
    clippy::indexing_slicing,
    reason = "テストの補助関数。固定の入力の切り出しで、範囲外ならテストが失敗してよい"
)]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use kana_kanji_converter::dictionary_management::data_structure::{
    DictionaryBuilder, Louds, Loudstxt3Builder, MovingTowardPrefixSearchHelper,
};
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use serde::Deserialize;
use swift_utils::{Character, characters};

// MARK: - golden の形

#[derive(Deserialize)]
struct EntryJson {
    ruby: String,
    word: String,
    lcid: i64,
    rcid: i64,
    mid: i64,
    value: u32,
    adjust: u32,
}

#[derive(Deserialize, Clone)]
struct FileJson {
    name: String,
    size: usize,
    fnv: String,
    b64: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BuildCase {
    name: String,
    base_name: String,
    shard_by_first_character: bool,
    shard_shift: Option<u32>,
    chars: Vec<String>,
    ids: Vec<u8>,
    entries: Vec<EntryJson>,
    files: Vec<FileJson>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RealBuild {
    identifier: String,
    entry_count: usize,
    files: Vec<FileJson>,
    same_as_shipped: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RealLouds {
    identifier: String,
    node_count: usize,
    child_hash: String,
    shard_count: usize,
    parsed_count: usize,
    parse_hash: String,
    ruby_count: usize,
    unmapped_ruby_count: usize,
    search_hash: String,
    search_mismatch: usize,
    negative_hash: String,
    prefix_hash: String,
    helper_hash: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SampleSearch {
    identifier: String,
    ruby: String,
    node_index: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Golden {
    build: Vec<BuildCase>,
    real_build: Vec<RealBuild>,
    real: Vec<RealLouds>,
    samples: Vec<SampleSearch>,
    missing_load_is_nil: bool,
    /// `[文字列, 書記素の数, スカラー列, 各書記素のスカラー列...]`
    graphemes: Vec<Vec<String>>,
    /// `[文字列, "1"（タブを含む）か "0"]`
    contains_tab: Vec<Vec<String>>,
}

fn golden() -> Golden {
    serde_json::from_str(include_str!("golden/dictionary.json")).expect("dictionary.json")
}

// MARK: - 補助

/// FNV-1a 64。Swift 側の `FnvHasher` と同じ並べ方。
struct Fnv(u64);

impl Fnv {
    const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }

    fn int(&mut self, v: i64) {
        self.u64(v as u64);
    }

    fn usize(&mut self, v: usize) {
        self.int(i64::try_from(v).expect("fits"));
    }

    fn string(&mut self, s: &str) {
        self.usize(s.len());
        self.bytes(s.as_bytes());
    }

    fn hex(&self) -> String {
        format!("{:016x}", self.0)
    }
}

fn fnv_of(data: &[u8]) -> String {
    let mut h = Fnv::new();
    h.bytes(data);
    h.hex()
}

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(char::from(TABLE[(n >> 18) as usize & 63]));
        out.push(char::from(TABLE[(n >> 12) as usize & 63]));
        out.push(if chunk.len() > 1 {
            char::from(TABLE[(n >> 6) as usize & 63])
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            char::from(TABLE[n as usize & 63])
        } else {
            '='
        });
    }
    out
}

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "AzooKeyGolden-{name}-{}-{}",
            std::process::id(),
            name.len()
        ));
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

fn sorted_file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("read_dir")
        .map(|e| {
            e.expect("entry")
                .file_name()
                .into_string()
                .expect("utf-8 name")
        })
        .collect();
    // ASCII のファイル名だけなので、バイト順で Swift の並べ替えと同じ。
    names.sort();
    names
}

/// 書き出したフォルダーのファイルを golden と突き合わせる。違いを文字列で返す。
fn compare_files(label: &str, dir: &Path, expected: &[FileJson], failures: &mut Vec<String>) {
    let names = sorted_file_names(dir);
    let expected_names: Vec<&str> = expected.iter().map(|f| f.name.as_str()).collect();
    if names.iter().map(String::as_str).collect::<Vec<_>>() != expected_names {
        failures.push(format!(
            "{label}: file names differ: rust {names:?} / swift {expected_names:?}"
        ));
        return;
    }
    for file in expected {
        let data = fs::read(dir.join(&file.name)).expect("read");
        if data.len() != file.size || fnv_of(&data) != file.fnv {
            failures.push(format!(
                "{label}/{}: rust size {} fnv {} / swift size {} fnv {}",
                file.name,
                data.len(),
                fnv_of(&data),
                file.size,
                file.fnv
            ));
        } else if let Some(b64) = &file.b64
            && &base64(&data) != b64
        {
            failures.push(format!("{label}/{}: body differs", file.name));
        }
    }
}

fn dictionary_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
    )
}

fn load_char_ids(louds_dir: &Path) -> HashMap<Character, u8> {
    let bytes = fs::read(louds_dir.join("charID.chid")).expect("charID.chid");
    DictionaryBuilder::char_id_map(&String::from_utf8(bytes).expect("utf-8"))
}

/// 識別子 `id` の loudstxt3 を、分割の番号の順に全部読む。
fn shard_files(louds_dir: &Path, id: &str) -> Vec<Vec<u8>> {
    let mut shards = Vec::new();
    loop {
        let path = louds_dir.join(format!("{id}{}.loudstxt3", shards.len()));
        if !path.exists() {
            return shards;
        }
        shards.push(fs::read(path).expect("read shard"));
    }
}

// MARK: - (a) 合成した入力の書き出し

#[test]
fn builder_output_matches_swift_for_synthetic_cases() {
    let g = golden();
    assert!(g.build.len() >= 20);
    let mut failures = Vec::new();
    for case in &g.build {
        let mut map: HashMap<Character, u8> = HashMap::new();
        for (c, id) in case.chars.iter().zip(&case.ids) {
            map.insert(Character::new(c).expect("one character"), *id);
        }
        let entries: Vec<DicdataElement> = case
            .entries
            .iter()
            .map(|e| {
                DicdataElement::new(
                    e.word.as_str(),
                    e.ruby.as_str(),
                    e.lcid,
                    e.rcid,
                    e.mid,
                    f32::from_bits(e.value),
                    f32::from_bits(e.adjust),
                    DicdataElementMetadata::EMPTY,
                )
            })
            .collect();
        let dir = TmpDir::new(&case.name);
        DictionaryBuilder::export_dictionary(
            &entries,
            &dir.0,
            &case.base_name,
            case.shard_by_first_character,
            &map,
            case.shard_shift,
        )
        .expect("export");
        compare_files(&case.name, &dir.0, &case.files, &mut failures);
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// MARK: - (a) 実辞書から読み戻して作り直す

#[test]
fn rebuilding_real_dictionary_matches_swift() {
    let g = golden();
    assert!(!g.real_build.is_empty());
    let louds_dir = dictionary_dir().join("louds");
    let char_ids = load_char_ids(&louds_dir);
    let mut failures = Vec::new();
    for case in &g.real_build {
        let mut entries: Vec<DicdataElement> = Vec::new();
        for data in shard_files(&louds_dir, &case.identifier) {
            let count = Louds::loudstxt3_entry_count(&data).unwrap_or(0);
            let indices: Vec<i64> = (0..count)
                .map(|i| i64::try_from(i).expect("fits"))
                .collect();
            entries.extend(Louds::parse_loudstxt3_binary(&data, &indices));
        }
        assert_eq!(
            entries.len(),
            case.entry_count,
            "{}: entry count",
            case.identifier
        );
        let dir = TmpDir::new(&format!("real{}", case.identifier.len()));
        DictionaryBuilder::export_dictionary(&entries, &dir.0, "ignored", true, &char_ids, None)
            .expect("export");
        compare_files(&case.identifier, &dir.0, &case.files, &mut failures);
        let same = sorted_file_names(&dir.0)
            .iter()
            .filter(|name| {
                fs::read(louds_dir.join(name)).ok() == fs::read(dir.0.join(name)).ok()
                    && louds_dir.join(name).exists()
            })
            .count();
        assert_eq!(
            same, case.same_as_shipped,
            "{}: same as shipped",
            case.identifier
        );
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// MARK: - (b) 実辞書を引いた結果

/// Swift の `analyze` と同じ手順で 1 つの識別子を調べる。
fn analyze(id: &str, dict_dir: &Path, char_ids: &HashMap<Character, u8>) -> RealLouds {
    let louds_dir = dict_dir.join("louds");
    let louds = Louds::load(id, dict_dir).expect("load");
    let node_count = fs::read(louds_dir.join(format!("{id}.loudschars2")))
        .expect("chars")
        .len();

    let mut child = Fnv::new();
    for p in 1..node_count {
        let r = louds.child_node_indices(p);
        child.usize(r.start);
        child.usize(r.end);
    }

    struct Ruby {
        ids: Vec<u8>,
        shard: usize,
        local: usize,
    }
    let mut parse = Fnv::new();
    let mut parsed_count = 0;
    let mut rubies: Vec<Ruby> = Vec::new();
    let mut unmapped = 0;
    let shards = shard_files(&louds_dir, id);
    for (shard, data) in shards.iter().enumerate() {
        let count = Louds::loudstxt3_entry_count(data).unwrap_or(0);
        parse.usize(count);
        for local in 0..count {
            let elements =
                Louds::parse_loudstxt3_binary(data, &[i64::try_from(local).expect("fits")]);
            parse.usize(elements.len());
            parsed_count += elements.len();
            for e in &elements {
                parse.string(&e.ruby);
                parse.string(&e.word);
                parse.int(e.lcid);
                parse.int(e.rcid);
                parse.int(e.mid);
                parse.u64(u64::from(e.base_value.to_bits()));
                parse.u64(u64::from(e.adjust.to_bits()));
                parse.u64(u64::from(e.metadata.raw_value()));
            }
            if let Some(first) = elements.first() {
                let mapped: Vec<Option<u8>> = characters(&first.ruby)
                    .iter()
                    .map(|c| char_ids.get(c).copied())
                    .collect();
                if mapped.iter().any(Option::is_none) {
                    unmapped += 1;
                } else {
                    rubies.push(Ruby {
                        ids: mapped.into_iter().flatten().collect(),
                        shard,
                        local,
                    });
                }
            }
        }
    }
    let mut bulk_total = 0;
    for data in &shards {
        let count = Louds::loudstxt3_entry_count(data).unwrap_or(0);
        let indices: Vec<i64> = (0..count)
            .map(|i| i64::try_from(i).expect("fits"))
            .collect();
        bulk_total += Louds::parse_loudstxt3_binary(data, &indices).len();
    }
    parse.usize(bulk_total);

    let mut search = Fnv::new();
    let mut mismatch = 0;
    for r in &rubies {
        let idx = louds.search_node_index(&r.ids);
        search.int(idx.map_or(-1, |i| i64::try_from(i).expect("fits")));
        if idx != Some(r.shard * DictionaryBuilder::ENTRIES_PER_SHARD + r.local) {
            mismatch += 1;
        }
    }

    let mut negative = Fnv::new();
    let extra = char_ids
        .get(&Character::from_char('ン'))
        .copied()
        .unwrap_or(1);
    let opt = |v: Option<usize>| v.map_or(-1, |i| i64::try_from(i).expect("fits"));
    for r in rubies.iter().step_by(7) {
        let mut with_extra = r.ids.clone();
        with_extra.push(extra);
        negative.int(opt(louds.search_node_index(&with_extra)));
        let mut with_max = vec![u8::MAX];
        with_max.extend(&r.ids);
        negative.int(opt(louds.search_node_index(&with_max)));
    }

    let mut prefix = Fnv::new();
    for r in rubies.iter().step_by(11) {
        let half = (r.ids.len() / 2).max(1);
        let p = &r.ids[..half];
        for (depth, max_count) in [(2, 50), (100, 10), (1, 1000)] {
            let result = louds.prefix_node_indices(p, depth, max_count);
            prefix.usize(result.len());
            for v in result {
                prefix.usize(v);
            }
        }
        let mut options: Vec<Vec<u8>> = vec![vec![r.ids[0], r.ids[0].wrapping_add(1)]];
        if r.ids.len() > 1 {
            options.push(vec![r.ids[1], r.ids[0]]);
        }
        let with_options = louds.prefix_node_indices_with_options(&options, 20);
        prefix.usize(with_options.len());
        for v in with_options {
            prefix.usize(v);
        }
        prefix.usize(louds.prefix_node_indices_with_options(&options, 0).len());
    }

    let mut helper_hash = Fnv::new();
    for r in rubies.iter().step_by(13) {
        let mut helper = MovingTowardPrefixSearchHelper::new(&louds);
        let half = &r.ids[..(r.ids.len() / 2).max(1)];
        let mut diverging = half.to_vec();
        diverging.push(r.ids[r.ids.len() - 1]);
        for target in [
            r.ids.as_slice(),
            half,
            diverging.as_slice(),
            r.ids.as_slice(),
        ] {
            let (updated, available) = helper.update(target);
            helper_hash.usize(usize::from(updated));
            helper_hash.usize(available);
        }
        helper_hash.usize(helper.indices.len());
        for &(d, i) in &helper.indices {
            helper_hash.usize(d);
            helper_hash.usize(i);
        }
        for v in helper.indices_in_depth(0..2) {
            helper_hash.usize(v);
        }
    }

    RealLouds {
        identifier: id.to_owned(),
        node_count,
        child_hash: child.hex(),
        shard_count: shards.len(),
        parsed_count,
        parse_hash: parse.hex(),
        ruby_count: rubies.len(),
        unmapped_ruby_count: unmapped,
        search_hash: search.hex(),
        search_mismatch: mismatch,
        negative_hash: negative.hex(),
        prefix_hash: prefix.hex(),
        helper_hash: helper_hash.hex(),
    }
}

#[test]
fn real_dictionary_lookups_match_swift() {
    let g = golden();
    let dict_dir = dictionary_dir();
    let louds_dir = dict_dir.join("louds");
    let char_ids = load_char_ids(&louds_dir);

    // 識別子の集合は Swift が見たものと同じ（`.louds` のファイルの一覧）。
    let mut identifiers: Vec<String> = fs::read_dir(&louds_dir)
        .expect("read_dir")
        .filter_map(|e| {
            let name = e.expect("entry").file_name().into_string().expect("utf-8");
            name.strip_suffix(".louds").map(str::to_owned)
        })
        .collect();
    identifiers.sort();
    assert_eq!(
        identifiers,
        g.real
            .iter()
            .map(|r| r.identifier.clone())
            .collect::<Vec<_>>()
    );
    assert!(g.real.len() > 200);

    let mut failures = Vec::new();
    let mut total_rubies = 0;
    let mut total_mismatch = 0;
    for expected in &g.real {
        let actual = analyze(&expected.identifier, &dict_dir, &char_ids);
        let mut diff = String::new();
        macro_rules! check {
            ($field:ident) => {
                if actual.$field != expected.$field {
                    let _ = write!(
                        diff,
                        " {}: rust {:?} / swift {:?};",
                        stringify!($field),
                        actual.$field,
                        expected.$field
                    );
                }
            };
        }
        check!(node_count);
        check!(child_hash);
        check!(shard_count);
        check!(parsed_count);
        check!(parse_hash);
        check!(ruby_count);
        check!(unmapped_ruby_count);
        check!(search_hash);
        check!(search_mismatch);
        check!(negative_hash);
        check!(prefix_hash);
        check!(helper_hash);
        if !diff.is_empty() {
            failures.push(format!("{}:{diff}", expected.identifier));
        }
        total_rubies += expected.ruby_count;
        total_mismatch += expected.search_mismatch;
    }
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
    // 実辞書の全 ruby を引いて、loudstxt3 の位置（シャード×2048+枠）と一致する（Swift の実測も 0 件の差）。
    assert!(total_rubies > 100_000, "rubies: {total_rubies}");
    assert_eq!(total_mismatch, 0);
}

#[test]
fn real_dictionary_sample_searches_match_swift() {
    let g = golden();
    let dict_dir = dictionary_dir();
    let char_ids = load_char_ids(&dict_dir.join("louds"));
    assert!(g.samples.len() >= 80);
    for s in &g.samples {
        let louds = Louds::load(&s.identifier, &dict_dir).expect("load");
        let ids: Vec<u8> = characters(&s.ruby)
            .iter()
            .map(|c| char_ids.get(c).copied().expect("mapped"))
            .collect();
        let actual = louds
            .search_node_index(&ids)
            .map_or(-1, |i| i64::try_from(i).expect("fits"));
        assert_eq!(actual, s.node_index, "{} {}", s.identifier, s.ruby);
    }
}

#[test]
fn missing_files_load_as_none_like_swift() {
    let g = golden();
    assert!(g.missing_load_is_nil);
    let dict_dir = dictionary_dir();
    assert!(Louds::load("[no-such-id]", &dict_dir).is_none());
    assert!(Louds::load("[30B7]x", &dict_dir).is_none());
}

#[test]
fn tab_detection_and_grapheme_counts_match_swift() {
    let g = golden();
    assert!(g.graphemes.len() >= 10);
    for row in &g.graphemes {
        let s = row.first().expect("string");
        let count: usize = row.get(1).expect("count").parse().expect("number");
        assert_eq!(characters(s).len(), count, "grapheme count of {s:?}");
    }
    assert_eq!(g.contains_tab.len(), g.graphemes.len());
    for row in &g.contains_tab {
        let s = row.first().expect("string");
        let contains = row.get(1).expect("flag") == "1";
        // ruby が空でなければ、word がタブを含むかどうかだけで決まる。
        assert_eq!(
            Loudstxt3Builder::is_valid_text("x", s),
            !contains,
            "contains tab: {s:?}"
        );
    }
}
