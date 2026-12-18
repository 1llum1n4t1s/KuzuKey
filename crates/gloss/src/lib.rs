//! 候補ウィンドウに出す語釈の辞書。
//!
//! 出典は Wiktionary 日本語版・日本語 WordNet・Wikipedia 日本語版の順（前のものに無い語だけ、後のもので補う）。どれにも無い語や読みの一部は、AI が書いた `data/supplement.tsv` で補う。`gloss-build` が作った 1 つのファイル（`Gloss/gloss.bin`）を、
//! ui が起動後の最初の候補で開き、候補の表記で引く。常駐するメモリを小さくするため、索引とキーだけを持ち、
//! 値は引いたときにファイルから読む。ファイルの形は次のとおり。
//!
//! ```text
//! "KZGLOSS1"                  8 バイト
//! count: u32 LE               項目の数
//! blob_offset: u32 LE         本体（キーと値の並び）の先頭の位置
//! 索引 × count                key_off, key_len, val_off, val_len（各 u32 LE。位置は本体の先頭からの値）。キーの UTF-8 バイト列の昇順
//! 本体
//! ```
//!
//! 値は UTF-8 の文章で、1 行が 1 つの語義（`読み<TAB>品詞<TAB>語釈`。読みはひらがなで、分からなければ空。
//! 読みは `,` で複数並べることがあり、`かく@書く` の `@` 以降は、その語義が表す漢字表記）。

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

const MAGIC: &[u8; 8] = b"KZGLOSS1";
const HEADER_LEN: usize = 16;
const RECORD_LEN: usize = 16;

/// 読み込んだ語釈の辞書。
pub struct Gloss {
    /// キーだけを索引の順に並べたもの。
    keys: Vec<u8>,
    records: Vec<Record>,
    values: Values,
    /// ファイルの中の、本体の先頭の位置。
    blob: usize,
}

struct Record {
    /// `keys` の中の位置。
    key_off: u32,
    key_len: u32,
    /// 本体の中の位置。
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
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).ok()?;
        // 全体は索引とキーを写すためだけに読み、ここで捨てる
        Self::parse(&bytes, Values::File(file))
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Option<Self> {
        let mut gloss = Self::parse(&bytes, Values::Memory(Vec::new()))?;
        gloss.values = Values::Memory(bytes);
        Some(gloss)
    }

    fn parse(bytes: &[u8], values: Values) -> Option<Self> {
        if bytes.get(..8)? != MAGIC {
            return None;
        }
        let count = read_u32(bytes, 8)? as usize;
        let blob = read_u32(bytes, 12)? as usize;
        let index_end = HEADER_LEN.checked_add(count.checked_mul(RECORD_LEN)?)?;
        if index_end > blob || blob > bytes.len() {
            return None;
        }
        let body = bytes.get(blob..)?;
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
            let key = body.get(start..start.checked_add(key_len as usize)?)?;
            // 値がファイルの外を指すものは、ここで壊れたファイルとする
            body.get(val_off as usize..(val_off as usize).checked_add(val_len as usize)?)?;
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
        if same.is_empty() {
            rows.iter()
                .filter(|(row_reading, _)| row_reading.is_empty())
                .map(|(_, rest)| *rest)
                .collect()
        } else {
            same
        }
    };
    chosen.join("\n")
}

/// 値のうち、読みが `reading` に合う語義だけ（読みの分からない語義には戻らない）。
fn senses_with_reading(value: &str, reading: &str) -> String {
    value
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(row_reading, _)| reading_matches(row_reading, reading))
        .map(|(_, rest)| rest)
        .collect::<Vec<_>>()
        .join("\n")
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
    let mut blob = Vec::new();
    // `BTreeMap<String, _>` の順序は UTF-8 バイト列の辞書順と一致する
    for (key, value) in entries {
        for part in [key.as_bytes(), value.as_bytes()] {
            index.extend_from_slice(&(blob.len() as u32).to_le_bytes());
            index.extend_from_slice(&(part.len() as u32).to_le_bytes());
            blob.extend_from_slice(part);
        }
    }
    let blob_offset = HEADER_LEN + index.len();
    let mut out = Vec::with_capacity(blob_offset + blob.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    out.extend_from_slice(&(blob_offset as u32).to_le_bytes());
    out.extend_from_slice(&index);
    out.extend_from_slice(&blob);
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
    fn empty_file_works() {
        let gloss = Gloss::from_bytes(encode(&BTreeMap::new())).expect("valid");
        assert!(gloss.is_empty());
        assert_eq!(gloss.lookup("a"), None);
    }
}
