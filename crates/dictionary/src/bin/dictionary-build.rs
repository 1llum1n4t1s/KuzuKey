use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use dictionary::format::{connection_bytes, read_connection, read_rows, word_key, Row};
use kana_kanji_converter::dictionary_management::affinity::{tables_from_bytes, ScoreTable};
use kana_kanji_converter::dictionary_management::data_structure::DictionaryBuilder;
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata,
};

const COST_UNIT: f32 = 500.0;
const MOZC_WEIGHT: f32 = 0.8;
const AZOOKEY_ONLY: f32 = -2.0;
const MOZC_ONLY: f32 = -1.0;
const MEANING_WEIGHT: f32 = 0.3;
const DEFAULT_MID: i64 = 501;
const UNUSED_CID: usize = CIDData::TOTAL_COUNT as usize;

const SCORING: &str = r#"{"format":3,"threshold":-19.0,"eos":true,"affinity":{"content":1.2,"content_cap":6.0,"neighbor":0.7,"far":0.8,"far_cap":4.0},"learned":4.0}
"#;

const EXTRA_MOZC_ID: usize = 1920;
const EXTRA_COST: f32 = 4000.0;
const GIVEN_NAME_MOZC_ID: usize = 1922;
const FAMILY_NAME_MOZC_ID: usize = 1923;
const ENGLISH_COST: f32 = 9200.0;
const ENGLISH_KATAKANA_COST: f32 = 8900.0;
const NAME_COST: f32 = 8300.0;
const NAME_STEP_COST: f32 = 5.0;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let (mozc, azookey, out, tables) = match arguments.as_slice() {
        [mozc, azookey, out] => (mozc, azookey, out, None),
        [mozc, azookey, out, tables] => (mozc, azookey, out, Some(tables)),
        _ => {
            return Err(
                "usage: dictionary-build <mozc data> <azooKey Dictionary> <out> [tables]".into(),
            )
        }
    };
    if out.exists() {
        return Err(format!("{} already exists", out.display()).into());
    }
    for directory in ["louds", "cb", "p"] {
        fs::create_dir_all(out.join(directory))?;
    }
    let words = match tables {
        Some(tables) => {
            let [words] = tables_from_bytes(&fs::read(tables.join("words.bin"))?)
                .ok_or("words.bin is broken")?;
            words
        }
        None => ScoreTable::default(),
    };
    write_words(mozc, azookey, &words, out)?;
    write_connections(mozc, azookey, out)?;
    let meanings: Vec<u8> = fs::read(azookey.join("mm.binary"))?
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|value| (f32::from_le_bytes(*value) * MEANING_WEIGHT).to_le_bytes())
        .collect();
    fs::write(out.join("mm.binary"), meanings)?;
    for entry in fs::read_dir(azookey.join("p"))? {
        let entry = entry?;
        fs::copy(entry.path(), out.join("p").join(entry.file_name()))?;
    }
    if let Some(tables) = tables {
        fs::copy(tables.join("affinity.bin"), out.join("affinity.bin"))?;
        fs::write(out.join("scoring.json"), SCORING)?;
    }
    Ok(())
}

fn to_katakana(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'ぁ'..='ゖ' => char::from_u32(u32::from(c) + 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn read_mozc_rows(mozc: &Path) -> Result<Vec<Row>, Box<dyn Error>> {
    let cids = CIDData::from_mozc();
    let cid = |id: &str| -> Result<i64, Box<dyn Error>> {
        Ok(*cids.get(id.parse::<usize>()?).ok_or("unknown Mozc id")?)
    };
    let mut rows = Vec::new();
    for index in 0..10 {
        let path = mozc.join(format!("dictionary_oss/dictionary{index:02}.txt"));
        for line in fs::read_to_string(path)?.lines() {
            let [ruby, lid, rid, cost, word] = line.split('\t').collect::<Vec<_>>()[..] else {
                continue;
            };
            rows.push(Row {
                ruby: to_katakana(ruby),
                word: word.into(),
                lcid: cid(lid)?,
                rcid: cid(rid)?,
                mid: DEFAULT_MID,
                value: -cost.parse::<f32>()? / COST_UNIT,
            });
        }
    }
    Ok(rows)
}

fn extra_rows(mozc: &[Row], azookey: &[Row]) -> Result<Vec<Row>, Box<dyn Error>> {
    let cid = *CIDData::from_mozc()
        .get(EXTRA_MOZC_ID)
        .ok_or("unknown Mozc id")?;
    let mut extra = Vec::new();
    for line in include_str!("../../data/extra-words.tsv").lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (ruby, word) = line
            .split_once('\t')
            .ok_or("extra-words.tsv: expected <reading>\\t<word>")?;
        let ruby = to_katakana(ruby);
        let mut rows = mozc.iter().chain(azookey);
        if rows.any(|row| row.ruby == ruby && row.word == word) {
            continue;
        }
        extra.push(Row {
            ruby,
            word: word.into(),
            lcid: cid,
            rcid: cid,
            mid: DEFAULT_MID,
            value: -EXTRA_COST / COST_UNIT,
        });
    }
    Ok(extra)
}

fn add_english(rows: &mut Vec<Row>) -> Result<(), Box<dyn Error>> {
    let cid = *CIDData::from_mozc()
        .get(EXTRA_MOZC_ID)
        .ok_or("unknown Mozc id")?;
    let mut known: HashSet<(String, String)> = rows
        .iter()
        .filter(|row| row.word.starts_with(|c: char| c.is_ascii_alphabetic()))
        .map(|row| (row.ruby.clone(), row.word.to_lowercase()))
        .collect();
    let mut with_katakana = HashSet::new();
    let row = |ruby: &str, word: &str, cost: f32| Row {
        ruby: ruby.into(),
        word: word.into(),
        lcid: cid,
        rcid: cid,
        mid: DEFAULT_MID,
        value: -cost / COST_UNIT,
    };
    let lines = include_str!("../../data/english-extra.tsv")
        .lines()
        .chain(include_str!("../../data/english.tsv").lines())
        .chain(include_str!("../../data/game-titles.tsv").lines());
    for line in lines {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (ruby, word) = line
            .split_once('\t')
            .ok_or("english.tsv: expected <reading>\\t<word>")?;
        let ruby = to_katakana(ruby);
        if !known.insert((ruby.clone(), word.to_lowercase())) {
            continue;
        }
        if with_katakana.insert(ruby.clone()) {
            rows.push(row(&ruby, &ruby, ENGLISH_KATAKANA_COST));
        }
        rows.push(row(&ruby, word, ENGLISH_COST));
    }
    Ok(())
}

fn add_names(rows: &mut Vec<Row>) -> Result<(), Box<dyn Error>> {
    let cids = CIDData::from_mozc();
    let cid = |id: usize| cids.get(id).copied().ok_or("unknown Mozc id");
    let (given, family) = (cid(GIVEN_NAME_MOZC_ID)?, cid(FAMILY_NAME_MOZC_ID)?);
    let lowest = -NAME_COST / COST_UNIT;
    let known: HashSet<(String, String)> = rows
        .iter()
        .filter(|row| row.value >= lowest)
        .map(|row| (row.ruby.clone(), row.word.clone()))
        .collect();
    let mut ranks = HashMap::<(String, i64), f32>::new();
    let mut added = HashSet::new();
    let lines = include_str!("../../data/names-extra.tsv")
        .lines()
        .chain(include_str!("../../data/names.tsv").lines());
    for line in lines {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let [ruby, word, kind] = line.split('\t').collect::<Vec<_>>()[..] else {
            return Err("names: expected <reading>\\t<word>\\t<kind>".into());
        };
        let cid = match kind {
            "名" => given,
            "姓" => family,
            _ => return Err(format!("names: unknown kind {kind}").into()),
        };
        let ruby = to_katakana(ruby);
        if known.contains(&(ruby.clone(), word.to_owned()))
            || !added.insert((ruby.clone(), word, cid))
        {
            continue;
        }
        let rank = ranks.entry((ruby.clone(), cid)).or_insert(0.0);
        let value = -(NAME_COST + *rank * NAME_STEP_COST) / COST_UNIT;
        *rank += 1.0;
        rows.push(Row {
            ruby,
            word: word.into(),
            lcid: cid,
            rcid: cid,
            mid: DEFAULT_MID,
            value,
        });
    }
    Ok(())
}

fn write_words(
    mozc: &Path,
    azookey: &Path,
    scores: &ScoreTable,
    out: &Path,
) -> Result<(), Box<dyn Error>> {
    let mut rows = read_mozc_rows(mozc)?;
    let azookey_rows = read_rows(azookey)?;
    rows.extend(extra_rows(&rows, &azookey_rows)?);
    let mut known = HashMap::<(&str, &str), (f32, i64)>::new();
    for row in &azookey_rows {
        let best = known
            .entry((&row.ruby, &row.word))
            .or_insert((row.value, row.mid));
        if row.value > best.0 {
            *best = (row.value, row.mid);
        }
    }
    for row in &mut rows {
        if let Some((value, mid)) = known.get(&(row.ruby.as_str(), row.word.as_str())) {
            row.mid = *mid;
            row.value = MOZC_WEIGHT * row.value + (1.0 - MOZC_WEIGHT) * value;
        } else {
            row.value += MOZC_ONLY;
        }
    }
    let from_mozc = rows.len();
    let in_mozc: HashSet<(&str, &str)> = rows
        .iter()
        .map(|row| (row.ruby.as_str(), row.word.as_str()))
        .collect();
    let is_new: Vec<bool> = azookey_rows
        .iter()
        .map(|row| !in_mozc.contains(&(row.ruby.as_str(), row.word.as_str())))
        .collect();
    rows.extend(
        azookey_rows
            .into_iter()
            .zip(is_new)
            .filter(|(_, is_new)| *is_new)
            .map(|(row, _)| Row {
                value: row.value + AZOOKEY_ONLY,
                ..row
            }),
    );
    for row in &mut rows {
        let (left, right) = word_key(&row.word, row.lcid, row.rcid);
        row.value += scores.get(left, right);
    }
    add_english(&mut rows)?;
    add_names(&mut rows)?;

    let characters = fs::read(azookey.join("louds/charID.chid"))?;
    let ids = DictionaryBuilder::char_id_map(std::str::from_utf8(&characters)?);
    let total = rows.len();
    let known_characters: HashSet<char> = std::str::from_utf8(&characters)?.chars().collect();
    rows.retain(|row| row.ruby.chars().all(|c| known_characters.contains(&c)));
    let limit = CIDData::extended_count() as i64;
    for cid in rows.iter().flat_map(|row| [row.lcid, row.rcid]) {
        if !(0..limit).contains(&cid) || cid == UNUSED_CID as i64 {
            return Err(format!("unexpected part of speech {cid}").into());
        }
    }
    println!(
        "words: {} (from Mozc {from_mozc}, dropped {})",
        rows.len(),
        total - rows.len()
    );
    let elements: Vec<DicdataElement> = rows
        .into_iter()
        .map(|row| {
            DicdataElement::new(
                row.word,
                row.ruby,
                row.lcid,
                row.rcid,
                row.mid,
                row.value,
                0.0,
                DicdataElementMetadata::EMPTY,
            )
        })
        .collect();
    let louds = out.join("louds");
    DictionaryBuilder::export_dictionary(&elements, &louds, "", true, &ids, None)?;
    fs::write(louds.join("charID.chid"), characters)?;
    Ok(())
}

fn matches(pattern: &str, feature: &str) -> bool {
    if let Some((head, rest)) = pattern.split_once('(') {
        if let Some((choices, tail)) = rest.split_once(')') {
            return choices
                .split('|')
                .any(|choice| matches(&format!("{head}{choice}{tail}"), feature));
        }
    }
    let mut fields = feature.split(',');
    pattern.trim_end_matches(',').split(',').all(|expected| {
        fields
            .next()
            .is_some_and(|f| expected == "*" || expected == f)
    })
}

fn boundary_values(rules: &str, kind: &str, features: &[&str]) -> Result<Vec<f32>, Box<dyn Error>> {
    let mut patterns = Vec::new();
    for line in rules.lines().filter(|line| !line.starts_with('#')) {
        if let [label, pattern, cost] = line.split_whitespace().collect::<Vec<_>>()[..] {
            if label == kind {
                patterns.push((pattern, -cost.parse::<f32>()? / COST_UNIT));
            }
        }
    }
    Ok(features
        .iter()
        .map(|feature| {
            patterns
                .iter()
                .find(|(pattern, _)| matches(pattern, feature))
                .map_or(0.0, |(_, value)| *value)
        })
        .collect())
}

fn write_connections(mozc: &Path, azookey: &Path, out: &Path) -> Result<(), Box<dyn Error>> {
    let definitions = fs::read_to_string(mozc.join("dictionary_oss/id.def"))?;
    let features: Vec<&str> = definitions
        .lines()
        .filter_map(|line| Some(line.split_once(' ')?.1))
        .collect();
    let rules = fs::read_to_string(mozc.join("rules/boundary.def"))?;
    let prefix = boundary_values(&rules, "PREFIX", &features)?;
    let suffix = boundary_values(&rules, "SUFFIX", &features)?;
    let costs = fs::read_to_string(mozc.join("dictionary_oss/connection_single_column.txt"))?
        .lines()
        .map(str::parse)
        .collect::<Result<Vec<f32>, _>>()?;
    let (size, costs) = costs.split_first().ok_or("empty connection")?;
    let size = *size as usize;
    if size != features.len() || costs.len() != size * size {
        return Err("the connection table does not match id.def".into());
    }

    let count = CIDData::extended_count();
    let mut sources = include_str!("../../data/cid-to-mozc.txt")
        .lines()
        .map(str::parse)
        .collect::<Result<Vec<usize>, _>>()?;
    if sources.len() != UNUSED_CID {
        return Err("cid-to-mozc.txt has an unexpected length".into());
    }
    sources.resize(count, 0);
    for (id, cid) in CIDData::from_mozc().into_iter().enumerate() {
        if cid >= CIDData::FIRST_EXTENDED {
            *sources.get_mut(cid as usize).ok_or("unknown id")? = id;
        }
    }
    let base: Vec<usize> = (0..count as i64)
        .map(|cid| CIDData::base(cid) as usize)
        .collect();
    let azookey_lines = (0..UNUSED_CID)
        .map(|rcid| read_connection(azookey, rcid, UNUSED_CID))
        .collect::<Result<Vec<_>, _>>()?;

    let (bos, eos) = (CIDData::Bos.cid() as usize, CIDData::Eos.cid() as usize);
    let mut bytes = 0;
    for (rcid, &former) in sources.iter().enumerate() {
        if rcid == UNUSED_CID {
            continue;
        }
        let mozc_line = &costs[former * size..(former + 1) * size];
        let azookey_line = &azookey_lines[base[rcid]];
        let line: Vec<f32> = sources
            .iter()
            .enumerate()
            .map(|(lcid, &latter)| {
                if lcid == UNUSED_CID {
                    return 0.0;
                }
                if lcid == eos {
                    return suffix[former];
                }
                let start = if rcid == bos { prefix[latter] } else { 0.0 };
                MOZC_WEIGHT * (start - mozc_line[latter] / COST_UNIT)
                    + (1.0 - MOZC_WEIGHT) * azookey_line[base[lcid]]
            })
            .collect();
        let line = connection_bytes(&line);
        bytes += line.len();
        fs::write(out.join(format!("cb/{rcid}.binary")), line)?;
    }
    println!("connections: {bytes} bytes");
    Ok(())
}
