use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use shared::user_dictionary::UserWord;

use crate::model::{Clock, Entry, Key, Record, Stamp, State, MAX_OBSERVED_AT};

pub const DEVICE_FORMAT: &str = "kuzukey-user-dictionary-sync";
pub const STATE_FORMAT: &str = "kuzukey-user-dictionary-sync-state";
pub const VERSION: u64 = 1;

pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_RECORDS: usize = 400_000;
pub const MAX_STATE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_STATE_RECORDS: usize = 1_000_000;

const MAX_READING_CHARS: usize = 256;
const MAX_WORD_CHARS: usize = 1024;
const MAX_COMMENT_CHARS: usize = 1024;
const MAX_POS_CHARS: usize = 64;
pub const MAX_STAMP_AT: u64 = 1 << 53;
pub const MAX_STAMP_SEQ: u32 = u32::MAX / 2;

pub fn is_device_id(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseError {
    TooLarge,
    NotJson,
    WrongFormat,
    NewerVersion,
    Invalid,
    TooManyRecords,
}

#[derive(Debug, Clone, Copy)]
struct Limits {
    bytes: u64,
    records: usize,
}

impl Limits {
    const DEVICE: Limits = Limits {
        bytes: MAX_FILE_BYTES,
        records: MAX_RECORDS,
    };
    const STATE: Limits = Limits {
        bytes: MAX_STATE_BYTES,
        records: MAX_STATE_RECORDS,
    };
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Deserialize)]
struct RawRecord {
    reading: String,
    word: String,
    pos: String,
    #[serde(default)]
    comment: Option<String>,
    #[serde(default)]
    deleted: bool,
    at: u64,
    #[serde(default)]
    seq: u32,
    by: String,
}

#[derive(Serialize)]
struct WireRecord<'a> {
    reading: &'a str,
    word: &'a str,
    pos: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<&'a str>,
    #[serde(skip_serializing_if = "is_false")]
    deleted: bool,
    at: u64,
    seq: u32,
    by: &'a str,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum MaybeRecord {
    Record(RawRecord),
    Other(serde::de::IgnoredAny),
}

fn too_long(text: &str, max_chars: usize) -> bool {
    text.len() > max_chars * 4 || text.chars().count() > max_chars
}

fn accept(raw: RawRecord) -> Option<Record> {
    if too_long(&raw.reading, MAX_READING_CHARS)
        || too_long(&raw.word, MAX_WORD_CHARS)
        || too_long(&raw.pos, MAX_POS_CHARS)
        || raw
            .comment
            .as_deref()
            .is_some_and(|comment| too_long(comment, MAX_COMMENT_CHARS))
        || !is_device_id(&raw.by)
        || raw.at > MAX_STAMP_AT
        || raw.seq > MAX_STAMP_SEQ
    {
        return None;
    }
    let comment = if raw.deleted {
        String::new()
    } else {
        raw.comment.unwrap_or_default()
    };
    let clean = UserWord {
        reading: raw.reading,
        word: raw.word,
        pos: raw.pos,
        comment,
    }
    .sanitized()
    .ok()?;
    Some(Record {
        key: Key::of(&clean),
        entry: Entry {
            comment: clean.comment,
            deleted: raw.deleted,
            stamp: Stamp {
                at: raw.at,
                seq: raw.seq,
                by: raw.by,
            },
        },
    })
}

fn record_line(key: &Key, entry: &Entry) -> String {
    serde_json::to_string(&WireRecord {
        reading: &key.reading,
        word: &key.word,
        pos: &key.pos,
        comment: (!entry.deleted).then_some(entry.comment.as_str()),
        deleted: entry.deleted,
        at: entry.stamp.at,
        seq: entry.stamp.seq,
        by: &entry.stamp.by,
    })
    .unwrap_or_default()
}

fn with_records(header: &str, state: &State) -> Vec<u8> {
    let mut text = String::with_capacity(header.len() + state.len() * 160 + 32);
    text.push_str(header.strip_suffix('}').unwrap_or(header));
    text.push_str(",\"records\":[");
    let mut first = true;
    for (key, entry) in state.iter() {
        text.push_str(if first { "\n" } else { ",\n" });
        first = false;
        text.push_str(&record_line(key, entry));
    }
    if !first {
        text.push('\n');
    }
    text.push_str("]}\n");
    text.into_bytes()
}

pub fn digest(device: &str, state: &State) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"kuzukey-user-dictionary-sync-digest\n");
    hasher.update(device.as_bytes());
    hasher.update(b"\n");
    for (key, entry) in state.iter() {
        hasher.update(record_line(key, entry).as_bytes());
        hasher.update(b"\n");
    }
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Deserialize)]
struct Header {
    #[serde(default)]
    format: Value,
    #[serde(default)]
    version: Value,
}

fn check_header(bytes: &[u8], expected: &str, limits: Limits) -> Result<(), ParseError> {
    if bytes.len() as u64 > limits.bytes {
        return Err(ParseError::TooLarge);
    }
    let header: Header = serde_json::from_slice(bytes).map_err(|_| ParseError::NotJson)?;
    if header.format.as_str() != Some(expected) {
        return Err(ParseError::WrongFormat);
    }
    match header.version.as_u64() {
        Some(VERSION) => Ok(()),
        Some(version) if version > VERSION => Err(ParseError::NewerVersion),
        _ => Err(ParseError::Invalid),
    }
}

fn collect(records: Vec<MaybeRecord>, limits: Limits) -> Result<(State, usize), ParseError> {
    if records.len() > limits.records {
        return Err(ParseError::TooManyRecords);
    }
    let total = records.len();
    let mut state = State::new();
    let mut kept = 0;
    for record in records {
        if let MaybeRecord::Record(raw) = record {
            if let Some(record) = accept(raw) {
                state.merge_record(record.key, record.entry);
                kept += 1;
            }
        }
    }
    Ok((state, total - kept))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceFile {
    pub device: String,
    pub computer: String,
    pub app_version: String,
    pub written_at: u64,
    pub state: State,
    pub dropped: usize,
    pub extra: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
struct RawDeviceFile {
    #[serde(default)]
    #[allow(dead_code)]
    format: Value,
    #[serde(default)]
    #[allow(dead_code)]
    version: Value,
    #[serde(default)]
    device: String,
    #[serde(default)]
    computer: String,
    #[serde(default)]
    app_version: String,
    #[serde(default)]
    written_at: u64,
    #[serde(default)]
    records: Vec<MaybeRecord>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

pub fn parse_device_file(bytes: &[u8]) -> Result<DeviceFile, ParseError> {
    parse_device_file_with(bytes, Limits::DEVICE)
}

fn parse_device_file_with(bytes: &[u8], limits: Limits) -> Result<DeviceFile, ParseError> {
    let bytes = shared::strip_bom(bytes);
    check_header(bytes, DEVICE_FORMAT, limits)?;
    let raw: RawDeviceFile = serde_json::from_slice(bytes).map_err(|_| ParseError::Invalid)?;
    if !is_device_id(&raw.device) {
        return Err(ParseError::Invalid);
    }
    let (state, dropped) = collect(raw.records, limits)?;
    Ok(DeviceFile {
        device: raw.device,
        computer: raw.computer.chars().take(64).collect(),
        app_version: raw.app_version.chars().take(32).collect(),
        written_at: raw.written_at,
        state,
        dropped,
        extra: raw.extra,
    })
}

#[derive(Serialize)]
struct DeviceHeader<'a> {
    format: &'static str,
    version: u64,
    device: &'a str,
    computer: &'a str,
    app_version: &'a str,
    written_at: u64,
    #[serde(flatten)]
    extra: &'a BTreeMap<String, Value>,
}

const KNOWN_DEVICE_KEYS: [&str; 7] = [
    "format",
    "version",
    "device",
    "computer",
    "app_version",
    "written_at",
    "records",
];

fn unknown_only(extra: &BTreeMap<String, Value>, known: &[&str]) -> BTreeMap<String, Value> {
    extra
        .iter()
        .filter(|(name, _)| !known.contains(&name.as_str()))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

pub fn write_device_file(
    device: &str,
    computer: &str,
    app_version: &str,
    written_at: u64,
    state: &State,
    extra: &BTreeMap<String, Value>,
) -> Vec<u8> {
    let extra = unknown_only(extra, &KNOWN_DEVICE_KEYS);
    let header = serde_json::to_string(&DeviceHeader {
        format: DEVICE_FORMAT,
        version: VERSION,
        device,
        computer,
        app_version,
        written_at,
        extra: &extra,
    })
    .unwrap_or_else(|_| "{}".to_string());
    with_records(&header, state)
}

pub const MAX_PENDING: usize = 8;

pub const MAX_HISTORY: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Published {
    pub digest: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<String>,
    pub at: u64,
    pub local_revision: u64,
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Seen {
    pub len: u64,
    pub modified: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub newer: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SyncRecord {
    pub clock: Clock,
    pub local_revision: u64,
    pub revision: u64,
    pub published: Option<Published>,
    pub seen: BTreeMap<String, Seen>,
    pub state: State,
    pub own_extra: BTreeMap<String, Value>,
    pub extra: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
struct RawSyncRecord {
    #[serde(default)]
    own_extra: BTreeMap<String, Value>,
    #[serde(default)]
    #[allow(dead_code)]
    format: Value,
    #[serde(default)]
    #[allow(dead_code)]
    version: Value,
    #[serde(default)]
    clock: Clock,
    #[serde(default)]
    local_revision: u64,
    #[serde(default)]
    revision: u64,
    #[serde(default)]
    published: Option<Published>,
    #[serde(default)]
    seen: BTreeMap<String, Seen>,
    #[serde(default)]
    records: Vec<MaybeRecord>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

#[derive(Serialize)]
struct StateHeader<'a> {
    format: &'static str,
    version: u64,
    clock: Clock,
    local_revision: u64,
    revision: u64,
    published: &'a Option<Published>,
    seen: &'a BTreeMap<String, Seen>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    own_extra: &'a BTreeMap<String, Value>,
    #[serde(flatten)]
    extra: &'a BTreeMap<String, Value>,
}

const KNOWN_STATE_KEYS: [&str; 10] = [
    "own_extra",
    "format",
    "version",
    "clock",
    "local_revision",
    "revision",
    "published",
    "seen",
    "records",
    "extra",
];

impl SyncRecord {
    pub fn parse(bytes: &[u8]) -> Result<SyncRecord, ParseError> {
        let bytes = shared::strip_bom(bytes);
        check_header(bytes, STATE_FORMAT, Limits::STATE)?;
        let raw: RawSyncRecord = serde_json::from_slice(bytes).map_err(|_| ParseError::Invalid)?;
        let (state, _) = collect(raw.records, Limits::STATE)?;
        let mut clock = raw.clock;
        if clock.at > MAX_OBSERVED_AT {
            clock = Clock::default();
            for (_, entry) in state.iter() {
                clock.observe(&entry.stamp);
            }
        }
        Ok(SyncRecord {
            clock,
            local_revision: raw.local_revision,
            revision: raw.revision,
            published: raw.published,
            seen: raw.seen,
            state,
            own_extra: raw.own_extra,
            extra: raw.extra,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let extra = unknown_only(&self.extra, &KNOWN_STATE_KEYS);
        let header = serde_json::to_string(&StateHeader {
            format: STATE_FORMAT,
            version: VERSION,
            clock: self.clock,
            local_revision: self.local_revision,
            revision: self.revision,
            published: &self.published,
            seen: &self.seen,
            own_extra: &self.own_extra,
            extra: &extra,
        })
        .unwrap_or_else(|_| "{}".to_string());
        with_records(&header, &self.state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn record(reading: &str, word: &str, deleted: bool, at: u64) -> Record {
        Record {
            key: Key {
                reading: reading.into(),
                word: word.into(),
                pos: "noun".into(),
            },
            entry: Entry {
                comment: if deleted {
                    String::new()
                } else {
                    "メモ".into()
                },
                deleted,
                stamp: Stamp {
                    at,
                    seq: 0,
                    by: A.into(),
                },
            },
        }
    }

    fn sample_state() -> State {
        State::from_records([
            record("い", "伊", false, 20),
            record("あ", "亜", false, 10),
            record("う", "宇", true, 30),
        ])
    }

    fn file_text(body: &str) -> Vec<u8> {
        format!(r#"{{"format":"{DEVICE_FORMAT}","version":1,"device":"{A}",{body}}}"#).into_bytes()
    }

    #[test]
    fn written_file_has_one_line_per_record_in_key_order_and_reads_back() {
        let state = sample_state();
        let bytes = write_device_file(A, "PC", "1.0.7", 1234, &state, &BTreeMap::new());
        let text = String::from_utf8(bytes.clone()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with(&format!(
            r#"{{"format":"{DEVICE_FORMAT}","version":1,"device":"{A}","computer":"PC","app_version":"1.0.7","written_at":1234,"records":["#
        )));
        assert_eq!(lines.len(), 5);
        assert!(lines[1].starts_with(
            r#"{"reading":"あ","word":"亜","pos":"noun","comment":"メモ","at":10,"seq":0,"by":"#
        ));
        assert!(lines[3].contains(r#""deleted":true"#) && !lines[3].contains("comment"));
        let parsed = parse_device_file(&bytes).unwrap();
        assert_eq!(parsed.state, state);
        assert_eq!(parsed.device, A);
        assert_eq!(parsed.computer, "PC");
        assert_eq!(parsed.written_at, 1234);
        assert_eq!(parsed.dropped, 0);
    }

    #[test]
    fn written_bytes_and_digest_do_not_change() {
        let mut state = sample_state();
        let special = record("え", "\"絵\\", false, 40);
        state.merge_record(special.key, special.entry);
        let extra = BTreeMap::from([("note".to_string(), Value::from("x"))]);
        let lines = [
            format!(
                r#"{{"reading":"あ","word":"亜","pos":"noun","comment":"メモ","at":10,"seq":0,"by":"{A}"}}"#
            ),
            format!(
                r#"{{"reading":"い","word":"伊","pos":"noun","comment":"メモ","at":20,"seq":0,"by":"{A}"}}"#
            ),
            format!(
                r#"{{"reading":"う","word":"宇","pos":"noun","deleted":true,"at":30,"seq":0,"by":"{A}"}}"#
            ),
            format!(
                r#"{{"reading":"え","word":"\"絵\\","pos":"noun","comment":"メモ","at":40,"seq":0,"by":"{A}"}}"#
            ),
        ];
        let expected = format!(
            "{{\"format\":\"{DEVICE_FORMAT}\",\"version\":1,\"device\":\"{A}\",\"computer\":\"PC\",\"app_version\":\"1\",\"written_at\":1,\"note\":\"x\",\"records\":[\n{}\n]}}\n",
            lines.join(",\n")
        );
        let bytes = write_device_file(A, "PC", "1", 1, &state, &extra);
        assert_eq!(String::from_utf8(bytes).unwrap(), expected);
        let mut hasher = Sha256::new();
        hasher.update(format!("kuzukey-user-dictionary-sync-digest\n{A}\n"));
        for line in &lines {
            hasher.update(format!("{line}\n"));
        }
        let hex: String = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(digest(A, &state), hex);
    }

    #[test]
    fn same_state_gives_the_same_digest_and_bytes_regardless_of_input_order() {
        let forward = sample_state();
        let backward = State::from_records(forward.records().into_iter().rev());
        assert_eq!(digest(A, &forward), digest(A, &backward));
        assert_eq!(
            write_device_file(A, "PC", "1", 1, &forward, &BTreeMap::new()),
            write_device_file(A, "PC", "1", 1, &backward, &BTreeMap::new())
        );
        assert_eq!(
            digest(A, &forward),
            digest(
                A,
                &parse_device_file(&write_device_file(
                    A,
                    "他",
                    "2",
                    99,
                    &forward,
                    &BTreeMap::new()
                ))
                .unwrap()
                .state
            )
        );
        assert_ne!(digest(A, &forward), digest(B, &forward));
        let mut changed = forward.clone();
        changed.merge_record(
            record("え", "絵", false, 40).key,
            record("え", "絵", false, 40).entry,
        );
        assert_ne!(digest(A, &forward), digest(A, &changed));
        assert_eq!(digest(A, &forward).len(), 64);
    }

    #[test]
    fn bom_is_skipped_and_broken_files_are_rejected_by_reason() {
        let body = file_text(r#""records":[]"#);
        let mut with_bom = b"\xEF\xBB\xBF".to_vec();
        with_bom.extend(&body);
        assert!(parse_device_file(&with_bom).is_ok());
        let text = write_device_file(A, "PC", "1", 1, &sample_state(), &BTreeMap::new());
        assert_eq!(
            parse_device_file(&text[..text.len() / 2]),
            Err(ParseError::NotJson)
        );
        assert_eq!(parse_device_file(b""), Err(ParseError::NotJson));
        assert_eq!(parse_device_file(b"nope"), Err(ParseError::NotJson));
        assert_eq!(parse_device_file(b"[1,2]"), Err(ParseError::WrongFormat));
        assert_eq!(
            parse_device_file(br#"{"format":"other","version":1}"#),
            Err(ParseError::WrongFormat)
        );
        assert_eq!(parse_device_file(b"{}"), Err(ParseError::WrongFormat));
        let newer = format!(r#"{{"format":"{DEVICE_FORMAT}","version":2,"records":"new shape"}}"#);
        assert_eq!(
            parse_device_file(newer.as_bytes()),
            Err(ParseError::NewerVersion)
        );
        let bad_version = format!(r#"{{"format":"{DEVICE_FORMAT}","version":"1"}}"#);
        assert_eq!(
            parse_device_file(bad_version.as_bytes()),
            Err(ParseError::Invalid)
        );
        let bad_device =
            format!(r#"{{"format":"{DEVICE_FORMAT}","version":1,"device":"../x","records":[]}}"#);
        assert_eq!(
            parse_device_file(bad_device.as_bytes()),
            Err(ParseError::Invalid)
        );
    }

    #[test]
    fn only_invalid_records_are_dropped() {
        let long_reading = "あ".repeat(257);
        let body = format!(
            r#""records":[
            {{"reading":"あ","word":"亜","pos":"noun","comment":"","at":1,"seq":0,"by":"{A}"}},
            {{"reading":"い","word":"伊","pos":"verb","comment":"品詞が不明","at":1,"seq":0,"by":"{A}"}},
            {{"reading":"{long_reading}","word":"長","pos":"noun","at":1,"seq":0,"by":"{A}"}},
            {{"reading":"う","word":"宇","pos":"noun","at":1,"seq":0,"by":"../../evil"}},
            {{"reading":"abc","word":"英","pos":"noun","at":1,"seq":0,"by":"{A}"}},
            {{"reading":"え","word":"{word}","pos":"noun","at":1,"seq":0,"by":"{A}"}},
            {{"reading":"お","word":"尾","pos":"noun","comment":"{comment}","at":1,"seq":0,"by":"{A}"}},
            {{"reading":"か","pos":"noun","at":1,"by":"{A}"}},
            "文字列",
            42,
            {{"reading":"き","word":"木","pos":"noun","deleted":true,"at":5,"seq":1,"by":"{B}"}}
            ]"#,
            word = "語".repeat(1025),
            comment = "コ".repeat(1025),
        );
        let parsed = parse_device_file(&file_text(&body)).unwrap();
        let keys: Vec<_> = parsed
            .state
            .iter()
            .map(|(key, entry)| (key.reading.clone(), key.pos.clone(), entry.deleted))
            .collect();
        assert_eq!(
            keys,
            [
                ("あ".to_string(), "noun".to_string(), false),
                ("い".to_string(), "noun".to_string(), false),
                ("き".to_string(), "noun".to_string(), true),
            ]
        );
        assert_eq!(parsed.dropped, 8);
    }

    #[test]
    fn too_large_or_too_many_records_skip_the_whole_file() {
        let bytes = write_device_file(A, "PC", "1", 1, &sample_state(), &BTreeMap::new());
        let small = Limits {
            bytes: 100,
            records: 10,
        };
        assert_eq!(
            parse_device_file_with(&bytes, small),
            Err(ParseError::TooLarge)
        );
        let few = Limits {
            bytes: 1 << 20,
            records: 2,
        };
        assert_eq!(
            parse_device_file_with(&bytes, few),
            Err(ParseError::TooManyRecords)
        );
        let exact = Limits {
            bytes: 1 << 20,
            records: 3,
        };
        assert!(parse_device_file_with(&bytes, exact).is_ok());
    }

    #[test]
    fn unknown_fields_are_kept_when_rewriting() {
        let body = r#""records":[],"future":{"a":[1,2]},"note":"x""#;
        let parsed = parse_device_file(&file_text(body)).unwrap();
        assert_eq!(parsed.extra.len(), 2);
        let rewritten = write_device_file(A, "PC", "1", 1, &parsed.state, &parsed.extra);
        let again = parse_device_file(&rewritten).unwrap();
        assert_eq!(again.extra, parsed.extra);
        assert!(String::from_utf8(rewritten)
            .unwrap()
            .contains(r#""future":{"a":[1,2]}"#));
        let mut extra = BTreeMap::new();
        extra.insert("device".to_string(), Value::from("x"));
        extra.insert("records".to_string(), Value::from(1));
        let bytes = write_device_file(A, "PC", "1", 1, &State::new(), &extra);
        assert_eq!(parse_device_file(&bytes).unwrap().device, A);
    }

    #[test]
    fn records_with_a_stamp_beyond_the_limits_are_dropped() {
        let line = |at: u64, seq: u64| {
            format!(
                r#"{{"reading":"あ","word":"亜","pos":"noun","comment":"","at":{at},"seq":{seq},"by":"{B}"}}"#
            )
        };
        let limit = (MAX_STAMP_AT, u64::from(MAX_STAMP_SEQ));
        let body = format!(
            r#""records":[{},{},{},{}]"#,
            line(limit.0, 0),
            line(limit.0 + 1, 0).replace("亜", "伊"),
            line(1, limit.1).replace("亜", "宇"),
            line(1, limit.1 + 1).replace("亜", "絵")
        );
        let file = parse_device_file(&file_text(&body)).unwrap();
        assert_eq!(file.dropped, 2);
        assert_eq!(file.state.len(), 2);
        assert_eq!(file.state.max_stamp().unwrap().at, MAX_STAMP_AT);
    }

    #[test]
    fn sync_record_round_trips_with_its_progress_and_unknown_fields() {
        let mut seen = BTreeMap::new();
        seen.insert(
            format!("{B}.json"),
            Seen {
                len: 10,
                modified: 20,
                device: Some(B.into()),
                newer: false,
            },
        );
        seen.insert(
            "newer.json".to_string(),
            Seen {
                len: 1,
                modified: 2,
                device: None,
                newer: true,
            },
        );
        let mut extra = BTreeMap::new();
        extra.insert("future".to_string(), Value::from("keep"));
        let mut own_extra = BTreeMap::new();
        own_extra.insert("header".to_string(), Value::from(1));
        let original = SyncRecord {
            own_extra,
            clock: Clock { at: 50, seq: 3 },
            local_revision: 7,
            revision: 9,
            published: Some(Published {
                digest: "d".into(),
                pending: vec!["p".into(), "q".into()],
                history: vec!["h".into()],
                at: 11,
                local_revision: 6,
                revision: 8,
            }),
            seen,
            state: sample_state(),
            extra,
        };
        let bytes = original.to_bytes();
        assert_eq!(SyncRecord::parse(&bytes).unwrap(), original);
        let mut with_bom = b"\xEF\xBB\xBF".to_vec();
        with_bom.extend(&bytes);
        assert_eq!(SyncRecord::parse(&with_bom).unwrap(), original);
        let device = write_device_file(A, "PC", "1", 1, &sample_state(), &BTreeMap::new());
        assert_eq!(SyncRecord::parse(&device), Err(ParseError::WrongFormat));
        assert_eq!(SyncRecord::parse(&bytes[..10]), Err(ParseError::NotJson));
        let minimal = format!(r#"{{"format":"{STATE_FORMAT}","version":1}}"#);
        assert_eq!(
            SyncRecord::parse(minimal.as_bytes()).unwrap(),
            SyncRecord::default()
        );
    }
}
