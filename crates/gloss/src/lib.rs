//! 候補ウィンドウに出す語釈の辞書。
//!
//! 出典は Wiktionary 日本語版・日本語 WordNet・Wikipedia 日本語版の順（前のものに無い語だけ、後のもので補う）。どれにも無い語や読みの一部は、AI が書いた `data/supplement.tsv` で補う。`gloss-build` が作った 1 つのファイル（`Gloss/gloss.bin`）を、
//! ui が起動後の最初の候補で開き、候補の表記で引く。常駐するメモリを小さくするため、索引とキーだけを持ち、
//! 値は引いたときにファイルから読む。ファイルの形は次のとおり。
//!
//! ```text
//! "KZGLOSS2"                  8 バイト
//! count: u32 LE               項目の数
//! keys_end: u32 LE            キーの並びの終わり（= 値の並びの先頭）の位置
//! 索引 × count                key_off, key_len, val_off, val_len（各 u32 LE。key_off はキーの並びの先頭から、val_off は値の並びの先頭からの位置）。キーの UTF-8 バイト列の昇順
//! キーの並び
//! 値の並び
//! ```
//!
//! 値の並びは大きい（語釈の本文）ので、開くときは先頭から `keys_end` までだけを読み、値は引くたびに読む。
//! 古い形式 `"KZGLOSS1"`（キーと値が交互に並ぶ本体が `keys_end` の位置から始まる）も読める。こちらは、開くときにファイル全体を読む。
//!
//! 値は UTF-8 の文章で、1 行が 1 つの語義（`読み<TAB>品詞<TAB>語釈`。読みはひらがなで、分からなければ空。
//! 読みは `,` で複数並べることがあり、`かく@書く` の `@` 以降は、その語義が表す漢字表記）。
//!
//! 品詞が `~` で始まる行は、語義の本文ではない補足で、読みの扱いは語義の行と同じ（読みで絞ると一緒に残る）。
//! 補足の行は、直前の語義の続き（`~例`・`~下`）か、その読みの語全体の説明（`~類`・`~源`）。古い `gloss.bin`
//! （補足の行が無い）も、そのまま読める。`~` の種類を知らない読み手は、品詞の欄に印が出るだけで壊れない。
//!
//! | 品詞の欄 | 語釈の欄 |
//! |---|---|
//! | `~例` | 直前の語義の用例 |
//! | `~下` | 直前の語義の下位の語義 |
//! | `~類` | 類義語（`、` 区切り） |
//! | `~源` | 語源 |

pub mod deinflect;
pub mod wikipedia;
pub mod wikitext;
pub mod wnja;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::os::windows::fs::FileExt;
use std::path::Path;

/// 補足の行の品詞の欄。
pub const EXAMPLE: &str = "~例";
pub const SUBSENSE: &str = "~下";
pub const SYNONYMS: &str = "~類";
pub const ETYMOLOGY: &str = "~源";

/// 品詞の欄が、語義の本文ではない補足の行の印か。
pub fn is_extra(pos: &str) -> bool {
    pos.starts_with('~')
}

const MAGIC: &[u8; 8] = b"KZGLOSS2";
/// キーと値が交互に並ぶ、古い形式。
const MAGIC_V1: &[u8; 8] = b"KZGLOSS1";
const HEADER_LEN: usize = 16;
const RECORD_LEN: usize = 16;

/// 読み込んだ語釈の辞書。
pub struct Gloss {
    /// キーだけを索引の順に並べたもの。
    keys: Vec<u8>,
    records: Vec<Record>,
    values: Values,
    /// ファイルの中の、値の並びの先頭の位置（古い形式では、本体の先頭）。
    blob: usize,
}

struct Record {
    /// `keys` の中の位置。
    key_off: u32,
    key_len: u32,
    /// 値の並びの中の位置。
    val_off: u32,
    val_len: u32,
}

/// 値の置き場所。
enum Values {
    /// 渡されたファイル全体。
    Memory(Vec<u8>),
    /// 開いたままのファイル。
    File(File),
}

impl Gloss {
    /// ファイルを開く。無い・壊れているときは `None`。
    pub fn open(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let file_len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        let mut bytes = vec![0; HEADER_LEN.min(file_len)];
        file.read_exact(&mut bytes).ok()?;
        // 索引とキーまでを読む（値の並びは読まない）。古い形式は、キーと値が交互に並ぶので、全体を読む
        let want = if bytes.get(..8)? == MAGIC {
            read_u32(&bytes, 12)? as usize
        } else {
            file_len
        };
        if want < HEADER_LEN || want > file_len {
            return None;
        }
        bytes.resize(want, 0);
        file.read_exact(bytes.get_mut(HEADER_LEN..)?).ok()?;
        Self::parse(&bytes, file_len, Values::File(file))
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        let mut gloss = Self::parse(&bytes, bytes.len(), Values::Memory(Vec::new()))?;
        gloss.values = Values::Memory(bytes);
        Some(gloss)
    }

    /// `bytes` は、ファイルの先頭から（少なくとも）キーの並びの終わりまで。`file_len` はファイル全体の長さ。
    fn parse(bytes: &[u8], file_len: usize, values: Values) -> Option<Self> {
        let current = match bytes.get(..8)? {
            magic if magic == MAGIC => true,
            magic if magic == MAGIC_V1 => false,
            _ => return None,
        };
        let count = read_u32(bytes, 8)? as usize;
        // 現行の形式では、キーの並びの終わり（= 値の並びの先頭）。古い形式では、本体の先頭
        let blob = read_u32(bytes, 12)? as usize;
        let index_end = HEADER_LEN.checked_add(count.checked_mul(RECORD_LEN)?)?;
        if index_end > blob || blob > bytes.len() || blob > file_len {
            return None;
        }
        let key_region = if current {
            bytes.get(index_end..blob)?
        } else {
            bytes.get(blob..)?
        };
        let values_len = file_len - blob;
        let mut keys = Vec::new();
        let mut records = Vec::with_capacity(count);
        for entry in bytes
            .get(HEADER_LEN..index_end)?
            .as_chunks::<RECORD_LEN>()
            .0
        {
            let start = read_u32(entry, 0)? as usize;
            let key_len = read_u32(entry, 4)?;
            let val_off = read_u32(entry, 8)?;
            let val_len = read_u32(entry, 12)?;
            let key = key_region.get(start..start.checked_add(key_len as usize)?)?;
            // 値がファイルの外を指すものは、ここで壊れたファイルとする
            if (val_off as usize).checked_add(val_len as usize)? > values_len {
                return None;
            }
            records.push(Record {
                key_off: u32::try_from(keys.len()).ok()?,
                key_len,
                val_off,
                val_len,
            });
            keys.extend_from_slice(key);
        }
        keys.shrink_to_fit();
        Some(Self {
            keys,
            records,
            values,
            blob,
        })
    }

    /// 項目の数。
    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// `key`（候補の表記）の語釈。1 行が 1 つの語義（`読み<TAB>品詞<TAB>語釈`）。
    pub fn lookup(&self, key: &str) -> Option<Cow<'_, str>> {
        let (mut low, mut high) = (0, self.records.len());
        while low < high {
            let middle = low + (high - low) / 2;
            let record = self.records.get(middle)?;
            let start = record.key_off as usize;
            let candidate = self.keys.get(start..start + record.key_len as usize)?;
            match candidate.cmp(key.as_bytes()) {
                std::cmp::Ordering::Equal => return self.value(record),
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
            }
        }
        None
    }

    fn value(&self, record: &Record) -> Option<Cow<'_, str>> {
        let start = self.blob.checked_add(record.val_off as usize)?;
        let len = record.val_len as usize;
        match &self.values {
            Values::Memory(bytes) => {
                let value = bytes.get(start..start.checked_add(len)?)?;
                std::str::from_utf8(value).ok().map(Cow::Borrowed)
            }
            Values::File(file) => {
                let mut value = vec![0; len];
                let mut done = 0;
                while done < len {
                    let at = u64::try_from(start.checked_add(done)?).ok()?;
                    match file.seek_read(value.get_mut(done..)?, at) {
                        Ok(0) | Err(_) => return None,
                        Ok(read) => done += read,
                    }
                }
                String::from_utf8(value).ok().map(Cow::Owned)
            }
        }
    }
}

/// 候補の表記の語釈。
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    /// 活用した形・助詞つきの形を、見出しの形（`言った` → `言う`）に戻して引いたときの、その見出しの形。
    pub lemma: Option<String>,
    /// `品詞<TAB>語釈` の行を並べた文章。
    pub senses: String,
}

impl Gloss {
    /// 候補の表記 `surface` と読み `reading`（ひらがな。空なら不明）の語釈。
    /// 表記そのもので引いて、無ければ見出しの形に戻して引く（`言った` → `言う`、`問題が` → `問題`）。
    pub fn find(&self, surface: &str, reading: &str) -> Option<Found> {
        if let Some(value) = self.lookup(surface) {
            let senses = senses_for(&value, reading);
            if !senses.is_empty() {
                return Some(Found {
                    lemma: None,
                    senses,
                });
            }
        }
        // 読みが合う原形を先に探し（行った → 行く / 行う を読みで分ける）、無ければ読みの分からない語義に戻る
        let lemmas = deinflect::lemmas(surface);
        for strict in [true, false] {
            for lemma in &lemmas {
                let Some(value) = self
                    .lookup(&lemma.text)
                    .filter(|value| lemma.kind.accepts(value))
                else {
                    continue;
                };
                let lemma_reading = lemma.reading(reading);
                let senses = if strict {
                    if lemma_reading.is_empty() {
                        continue;
                    }
                    senses_with_reading(&value, &lemma_reading)
                } else {
                    senses_for(&value, &lemma_reading)
                };
                if !senses.is_empty() {
                    return Some(Found {
                        lemma: Some(lemma.text.clone()),
                        senses,
                    });
                }
            }
        }
        None
    }
}

/// 語義の読みの欄（`わたし,わたくし`・`かく@書く`）が、`reading` を含むか。
fn reading_matches(field: &str, reading: &str) -> bool {
    let readings = field
        .split_once('@')
        .map_or(field, |(readings, _)| readings);
    readings.split(',').any(|candidate| candidate == reading)
}

/// 値のうち、候補の読み `reading`（ひらがな。空なら不明）に合う語義を、`品詞<TAB>語釈` の行で返す。
///
/// 読みが分かる候補には、同じ読みの語義を出す（同じ表記の別の語の語釈を出さない）。
/// 同じ読みの語義が無ければ、辞書にも読みが無い語義だけを出す。
pub fn senses_for(value: &str, reading: &str) -> String {
    let rows: Vec<(&str, &str)> = value
        .lines()
        .filter_map(|line| {
            let (row_reading, rest) = line.split_once('\t')?;
            Some((row_reading, rest))
        })
        .collect();
    let chosen: Vec<&str> = if reading.is_empty() {
        rows.iter().map(|(_, rest)| *rest).collect()
    } else {
        let same: Vec<&str> = rows
            .iter()
            .filter(|(row_reading, _)| reading_matches(row_reading, reading))
            .map(|(_, rest)| *rest)
            .collect();
        // 補足の行（用例・類義語など）だけが合っても、同じ読みの語義があるとはしない
        if !has_sense(&same) {
            rows.iter()
                .filter(|(row_reading, _)| row_reading.is_empty())
                .map(|(_, rest)| *rest)
                .collect()
        } else {
            same
        }
    };
    join_senses(&chosen)
}

/// 値のうち、読みが `reading` に合う語義だけ（読みの分からない語義には戻らない）。
fn senses_with_reading(value: &str, reading: &str) -> String {
    let chosen: Vec<&str> = value
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(row_reading, _)| reading_matches(row_reading, reading))
        .map(|(_, rest)| rest)
        .collect();
    join_senses(&chosen)
}

/// `品詞<TAB>語釈` の行に、語義の本文の行（補足の行ではないもの）があるか。
fn has_sense(rows: &[&str]) -> bool {
    rows.iter()
        .any(|row| !row.split('\t').next().is_some_and(is_extra))
}

/// 行をつなぐ。語義の本文が 1 つも無いときは、補足の行だけを出さず空にする。
fn join_senses(rows: &[&str]) -> String {
    if has_sense(rows) {
        rows.join("\n")
    } else {
        String::new()
    }
}

/// XML の文字の参照を戻す。
pub fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let raw = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(raw.try_into().ok()?))
}

/// 項目からファイルの中身を作る。キーの重複は `BTreeMap` が無くしている。
pub fn encode(entries: &BTreeMap<String, String>) -> Vec<u8> {
    let mut index = Vec::with_capacity(entries.len() * RECORD_LEN);
    let mut keys = Vec::new();
    let mut values = Vec::new();
    // `BTreeMap<String, _>` の順序は UTF-8 バイト列の辞書順と一致する
    for (key, value) in entries {
        for (part, blob) in [(key, &mut keys), (value, &mut values)] {
            index.extend_from_slice(&(blob.len() as u32).to_le_bytes());
            index.extend_from_slice(&(part.len() as u32).to_le_bytes());
            blob.extend_from_slice(part.as_bytes());
        }
    }
    let keys_end = HEADER_LEN + index.len() + keys.len();
    let mut out = Vec::with_capacity(keys_end + values.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    out.extend_from_slice(&(keys_end as u32).to_le_bytes());
    out.extend_from_slice(&index);
    out.extend_from_slice(&keys);
    out.extend_from_slice(&values);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Gloss {
        let mut entries = BTreeMap::new();
        entries.insert("辞書".to_string(), "名詞\t言葉を集めた本。".to_string());
        entries.insert("あ".to_string(), "感動詞\t驚き。".to_string());
        entries.insert("桜".to_string(), "名詞\t花の名。".to_string());
        Gloss::from_bytes(encode(&entries)).expect("valid file")
    }

    #[test]
    fn lookup_finds_every_key() {
        let gloss = sample();
        assert_eq!(gloss.len(), 3);
        assert_eq!(
            gloss.lookup("辞書").as_deref(),
            Some("名詞\t言葉を集めた本。")
        );
        assert_eq!(gloss.lookup("あ").as_deref(), Some("感動詞\t驚き。"));
        assert_eq!(gloss.lookup("桜").as_deref(), Some("名詞\t花の名。"));
        assert_eq!(gloss.lookup("梅"), None);
        assert_eq!(gloss.lookup(""), None);
    }

    #[test]
    fn opened_file_reads_the_same_values() {
        let entries = BTreeMap::from([
            ("あ".to_string(), "感動詞\t驚き。".to_string()),
            ("辞書".to_string(), "名詞\t言葉を集めた本。".to_string()),
            ("桜".to_string(), String::new()),
        ]);
        let path = std::env::temp_dir().join(format!("gloss-open-{}.bin", std::process::id()));
        std::fs::write(&path, encode(&entries)).expect("write");
        let gloss = Gloss::open(&path).expect("valid file");
        assert_eq!(gloss.len(), entries.len());
        // 同じ値を続けて引いても、読む位置がずれない
        for (key, value) in entries.iter().chain(entries.iter()) {
            assert_eq!(gloss.lookup(key).as_deref(), Some(value.as_str()));
        }
        assert_eq!(gloss.lookup("梅"), None);
        drop(gloss);
        std::fs::remove_file(path).expect("remove");
    }

    #[test]
    fn broken_files_are_rejected_not_panicked() {
        let good = encode(&BTreeMap::from([("a".to_string(), "b".to_string())]));
        assert!(Gloss::from_bytes(Vec::new()).is_none());
        assert!(Gloss::from_bytes(b"NOTGLOSS________".to_vec()).is_none());
        // 索引が本体の外を指していても、引いて落ちない
        let mut broken = good.clone();
        let last = broken.len() - 1;
        broken.truncate(last);
        if let Some(gloss) = Gloss::from_bytes(broken) {
            assert_eq!(gloss.lookup("a"), None);
        }
        let mut huge_count = good;
        huge_count[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Gloss::from_bytes(huge_count).is_none());
    }

    #[test]
    fn senses_follow_the_reading_of_the_candidate() {
        let value =
            "せい\t名詞\t生命。\nなま\t名詞\t加工していないこと。\n\t名詞\t読みの分からない語義。";
        assert_eq!(senses_for(value, "せい"), "名詞\t生命。");
        assert_eq!(senses_for(value, "なま"), "名詞\t加工していないこと。");
        // 同じ読みが無ければ、読みの分からない語義だけ
        assert_eq!(senses_for(value, "しょう"), "名詞\t読みの分からない語義。");
        // 候補の読みが分からなければ、すべて
        assert_eq!(senses_for(value, "").lines().count(), 3);
        assert_eq!(senses_for("せい\t名詞\t生命。", "なま"), "");
        assert_eq!(senses_for("", "せい"), "");
    }

    #[test]
    fn find_goes_back_to_the_dictionary_form() {
        let entries = BTreeMap::from([
            ("言う".to_string(), "いう\t動詞\t言葉にする。".to_string()),
            (
                "行く".to_string(),
                "いく\t動詞\t向かう。\nゆく\t動詞\t去る。".to_string(),
            ),
            ("行う".to_string(), "おこなう\t動詞\t実施する。".to_string()),
            (
                "問題".to_string(),
                "もんだい\t名詞\t解くべきこと。".to_string(),
            ),
            ("人".to_string(), "ひと\t名詞\t人間。".to_string()),
        ]);
        let gloss = Gloss::from_bytes(encode(&entries)).expect("valid");
        let found = gloss.find("言った", "いった").expect("found");
        assert_eq!(found.lemma.as_deref(), Some("言う"));
        assert_eq!(found.senses, "動詞\t言葉にする。");
        // 読みで、同じ形の別の語を区別する
        assert_eq!(
            gloss.find("行った", "いった").and_then(|f| f.lemma),
            Some("行く".to_string())
        );
        assert_eq!(
            gloss.find("行った", "おこなった").and_then(|f| f.lemma),
            Some("行う".to_string())
        );
        // 表記そのものが載っていれば、見出しの形には戻さない
        let found = gloss.find("問題", "もんだい").expect("found");
        assert_eq!(found.lemma, None);
        let found = gloss.find("問題が", "もんだいが").expect("found");
        assert_eq!(found.lemma.as_deref(), Some("問題"));
        // 品詞が合わない語（動詞の形の名詞）は出さない。載っていなければ None
        assert_eq!(gloss.find("人った", "ひとった"), None);
        assert_eq!(gloss.find("彼は", ""), None);
    }

    #[test]
    fn reading_field_accepts_lists_and_form_restrictions() {
        let value = "わたし,わたくし\t代名詞\t一人称。\nし\t造語成分\t個人の。\nかく@書く\t動詞\t書く意味。";
        assert_eq!(senses_for(value, "わたくし"), "代名詞\t一人称。");
        assert_eq!(senses_for(value, "し"), "造語成分\t個人の。");
        assert_eq!(senses_for(value, "かく"), "動詞\t書く意味。");
        assert_eq!(senses_for(value, "わ"), "");
    }

    #[test]
    fn exact_reading_wins_over_unknown_reading_when_deinflecting() {
        let entries = BTreeMap::from([
            ("行う".to_string(), "\t動詞\t実施する。".to_string()),
            ("行く".to_string(), "いく\t動詞\t向かう。".to_string()),
        ]);
        let gloss = Gloss::from_bytes(encode(&entries)).expect("valid");
        let found = gloss.find("行った", "いった").expect("found");
        assert_eq!(found.lemma.as_deref(), Some("行く"));
        // 読みが分からない候補は、読みが空の語義でも出す
        assert!(gloss.find("行った", "").is_some());
    }

    #[test]
    fn extra_rows_follow_the_reading_of_their_sense() {
        let value = "せい\t名詞\t生命。\nせい\t~例\t生を受ける。\nせい\t~類\t命、いのち\nなま\t名詞\t加工していないこと。\nなま\t~例\t生で食べる。\n\t~源\t読みの分からない語源。";
        assert_eq!(
            senses_for(value, "せい"),
            "名詞\t生命。\n~例\t生を受ける。\n~類\t命、いのち"
        );
        assert_eq!(
            senses_for(value, "なま"),
            "名詞\t加工していないこと。\n~例\t生で食べる。"
        );
        // 読みが合わないときは、読みの分からない語義だけ。補足の行だけなら、何も出さない
        assert_eq!(senses_for(value, "しょう"), "");
        let extended = format!("{value}\n\t名詞\t読みの分からない語義。\n\t~例\t用例。");
        assert_eq!(
            senses_for(&extended, "しょう"),
            "~源\t読みの分からない語源。\n名詞\t読みの分からない語義。\n~例\t用例。"
        );
        assert_eq!(senses_for(value, "").lines().count(), 6);
        assert!(
            is_extra(EXAMPLE) && is_extra(SUBSENSE) && is_extra(SYNONYMS) && is_extra(ETYMOLOGY)
        );
        assert!(!is_extra("名詞"));
    }

    /// 古い形式（キーと値が交互に並ぶ本体）のファイルの中身。
    fn encode_v1(entries: &BTreeMap<String, String>) -> Vec<u8> {
        let mut index = Vec::new();
        let mut blob = Vec::new();
        for (key, value) in entries {
            for part in [key, value] {
                index.extend_from_slice(&(blob.len() as u32).to_le_bytes());
                index.extend_from_slice(&(part.len() as u32).to_le_bytes());
                blob.extend_from_slice(part.as_bytes());
            }
        }
        let mut out = MAGIC_V1.to_vec();
        out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        out.extend_from_slice(&((HEADER_LEN + index.len()) as u32).to_le_bytes());
        out.extend_from_slice(&index);
        out.extend_from_slice(&blob);
        out
    }

    #[test]
    fn old_format_files_still_open() {
        let entries = BTreeMap::from([
            ("あ".to_string(), "\t感動詞\t驚き。".to_string()),
            (
                "辞書".to_string(),
                "じしょ\t名詞\t言葉を集めた本。".to_string(),
            ),
        ]);
        let from_memory = Gloss::from_bytes(encode_v1(&entries)).expect("valid");
        assert_eq!(
            from_memory.lookup("辞書").as_deref(),
            Some("じしょ\t名詞\t言葉を集めた本。")
        );
        let path = std::env::temp_dir().join(format!("gloss-v1-{}.bin", std::process::id()));
        std::fs::write(&path, encode_v1(&entries)).expect("write");
        let opened = Gloss::open(&path).expect("valid file");
        for (key, value) in &entries {
            assert_eq!(opened.lookup(key).as_deref(), Some(value.as_str()));
        }
        drop(opened);
        std::fs::remove_file(path).expect("remove");
    }

    #[test]
    fn open_reads_only_up_to_the_keys_and_rejects_cut_files() {
        let entries = BTreeMap::from([
            ("あ".to_string(), "x".repeat(1000)),
            ("辞書".to_string(), "y".repeat(2000)),
        ]);
        let bytes = encode(&entries);
        let dir = std::env::temp_dir();
        let whole = dir.join(format!("gloss-v2-{}.bin", std::process::id()));
        std::fs::write(&whole, &bytes).expect("write");
        let gloss = Gloss::open(&whole).expect("valid file");
        // 値は、引くときにファイルから読む。キーの並びの終わりまでしか持たない
        assert_eq!(gloss.lookup("辞書").map(|value| value.len()), Some(2000));
        drop(gloss);
        std::fs::remove_file(&whole).expect("remove");
        // 値の途中で切れたファイルは、開くときに壊れているとする
        let cut = dir.join(format!("gloss-v2-cut-{}.bin", std::process::id()));
        std::fs::write(&cut, &bytes[..bytes.len() - 10]).expect("write");
        assert!(Gloss::open(&cut).is_none());
        std::fs::remove_file(&cut).expect("remove");
        // 先頭だけのファイルも、落ちずに壊れているとする
        let short = dir.join(format!("gloss-v2-short-{}.bin", std::process::id()));
        std::fs::write(&short, &bytes[..10]).expect("write");
        assert!(Gloss::open(&short).is_none());
        std::fs::remove_file(&short).expect("remove");
    }

    #[test]
    fn extras_alone_do_not_make_a_reading_match() {
        let value = "したて\t~例\t下手に出る。\nうまい\t名詞\t上手。\nうまい\t~例\t字が下手だ。\nひとつき\t~例\t一月かかる。\nひとつき\t~類\t一か月";
        // 補足の行だけの読みは、同じ読みの語義があるとはしない
        assert_eq!(senses_for(value, "したて"), "");
        assert_eq!(senses_for(value, "ひとつき"), "");
        assert_eq!(
            senses_for(value, "うまい"),
            "名詞\t上手。\n~例\t字が下手だ。"
        );
        // 読みが分からないときも、語義が無ければ何も出さない
        assert_eq!(senses_for("したて\t~例\t下手に出る。", ""), "");
        assert_eq!(
            senses_with_reading("したて\t~例\t下手に出る。", "したて"),
            ""
        );
    }

    #[test]
    fn broken_keys_end_is_rejected() {
        let entries = BTreeMap::from([
            ("あ".to_string(), "\t名詞\t驚き。".to_string()),
            ("辞書".to_string(), "じしょ\t名詞\t本。".to_string()),
        ]);
        let bytes = encode(&entries);
        let dir = std::env::temp_dir();
        let keys_end = u32::from_le_bytes(bytes[12..16].try_into().expect("4 bytes")) as usize;
        let key_bytes = "あ".len() + "辞書".len();
        let index_end = keys_end - key_bytes;
        // keys_end の値を変えた、壊れたファイル（キーの途中・索引の中・ファイルの外・ヘッダー未満）
        for (name, broken) in [
            ("middle_of_keys", keys_end - 2),
            ("inside_values", keys_end + 2),
            ("inside_index", index_end - 1),
            ("outside", bytes.len() + 1),
            ("header", 4),
            ("huge", u32::MAX as usize),
        ] {
            let mut copy = bytes.clone();
            copy[12..16].copy_from_slice(&(broken as u32).to_le_bytes());
            assert!(Gloss::from_bytes(copy.clone()).is_none(), "{name}");
            let path = dir.join(format!("gloss-broken-{name}-{}.bin", std::process::id()));
            std::fs::write(&path, &copy).expect("write");
            let opened = Gloss::open(&path);
            std::fs::remove_file(&path).expect("remove");
            assert!(opened.is_none(), "{name}");
        }
    }

    #[test]
    fn files_without_extra_rows_still_read() {
        // 補足の行ができる前の形式の値（語義の行だけ）も、そのまま読める
        let entries = BTreeMap::from([(
            "辞書".to_string(),
            "じしょ\t名詞\t言葉を集めた本。\nじしょ\t名詞\t別の意味。".to_string(),
        )]);
        let gloss = Gloss::from_bytes(encode(&entries)).expect("valid");
        let found = gloss.find("辞書", "じしょ").expect("found");
        assert_eq!(found.senses, "名詞\t言葉を集めた本。\n名詞\t別の意味。");
    }

    #[test]
    fn empty_file_works() {
        let gloss = Gloss::from_bytes(encode(&BTreeMap::new())).expect("valid");
        assert!(gloss.is_empty());
        assert_eq!(gloss.lookup("a"), None);
    }
}
