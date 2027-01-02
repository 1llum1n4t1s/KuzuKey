use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::Path;

use swift_utils::string_utils::replacing_occurrences;
use swift_utils::{Character, characters, nfc};

use super::compare_characters;
use super::louds::Louds;
use super::trap::{to_u16, to_u32};
use crate::dictionary_management::entry::DicdataElement;

pub struct DictionaryBuilder;

impl DictionaryBuilder {
    pub const SHARD_SHIFT: u32 = 11;
    pub const ENTRIES_PER_SHARD: usize = 1 << Self::SHARD_SHIFT;
    pub const LOCAL_MASK: usize = Self::ENTRIES_PER_SHARD - 1;

    pub fn export_dictionary(
        entries: &[DicdataElement],
        directory: &Path,
        base_name: &str,
        shard_by_first_character: bool,
        char2u8: &HashMap<Character, u8>,
        custom_shard_shift: Option<u32>,
    ) -> io::Result<()> {
        let entries: Vec<&DicdataElement> = entries
            .iter()
            .filter(|e| Loudstxt3Builder::is_valid_text(&e.ruby, &e.word))
            .collect();
        let shard_shift = custom_shard_shift.unwrap_or(Self::SHARD_SHIFT);
        let entries_per_shard = 1_i64.checked_shl(shard_shift).unwrap_or(0);
        let local_mask = entries_per_shard - 1;
        if shard_by_first_character {
            let mut groups: Vec<(Character, Vec<&DicdataElement>)> = Vec::new();
            let mut group_index: HashMap<Character, usize> = HashMap::new();
            for e in &entries {
                let first = characters(&e.ruby)
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| Character::from_char('\0'));
                if let Some(&i) = group_index.get(&first) {
                    if let Some((_, group)) = groups.get_mut(i) {
                        group.push(e);
                    }
                } else {
                    group_index.insert(first.clone(), groups.len());
                    groups.push((first, vec![e]));
                }
            }
            groups.sort_by(|a, b| compare_characters(&a.0, &b.0));
            for (fc, group) in &groups {
                let id = Self::escaped_identifier(fc.as_str());
                let louds_url = directory.join(format!("{id}.louds"));
                let chars_url = directory.join(format!("{id}.loudschars2"));
                let (bits, chars) = Self::build_louds(group, char2u8);
                Self::write_louds(&bits, &chars, &louds_url, &chars_url)?;
                let words = Self::make_louds_words(&bits);
                let louds = Louds::new(words, &chars);
                Self::write_loudstxt3_shards_aligned(
                    group,
                    &id,
                    &louds,
                    char2u8,
                    directory,
                    shard_shift,
                    entries_per_shard,
                    local_mask,
                )?;
            }
        } else {
            let id = base_name;
            let louds_url = directory.join(format!("{id}.louds"));
            let chars_url = directory.join(format!("{id}.loudschars2"));
            let (bits, chars) = Self::build_louds(&entries, char2u8);
            Self::write_louds(&bits, &chars, &louds_url, &chars_url)?;
            let words = Self::make_louds_words(&bits);
            let louds = Louds::new(words, &chars);
            Self::write_loudstxt3_shards_aligned(
                &entries,
                id,
                &louds,
                char2u8,
                directory,
                shard_shift,
                entries_per_shard,
                local_mask,
            )?;
        }
        Ok(())
    }

    pub fn export_dictionary_with_char_id_file(
        entries: &[DicdataElement],
        directory: &Path,
        base_name: &str,
        shard_by_first_character: bool,
        char_id_file: &Path,
        shard_shift: Option<u32>,
    ) -> io::Result<()> {
        let bytes = fs::read(char_id_file)?;
        let string = String::from_utf8(bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let map = Self::char_id_map(&string);
        Self::export_dictionary(
            entries,
            directory,
            base_name,
            shard_by_first_character,
            &map,
            shard_shift,
        )
    }

    #[expect(
        clippy::expect_used,
        clippy::panic,
        reason = "Swift の UInt8(offset) と Dictionary(uniqueKeysWithValues:) は収まらない・重複で停止する"
    )]
    #[must_use]
    pub fn char_id_map(string: &str) -> HashMap<Character, u8> {
        let mut map = HashMap::new();
        for (offset, character) in characters(string).into_iter().enumerate() {
            let id = u8::try_from(offset).expect("charID offset does not fit in UInt8");
            if map.insert(character, id).is_some() {
                panic!("Duplicate values for key in charID");
            }
        }
        map
    }

    #[must_use]
    pub fn make_louds_data(bits: &[bool]) -> Vec<u8> {
        Self::make_louds_words(bits)
            .into_iter()
            .flat_map(u64::to_le_bytes)
            .collect()
    }

    #[must_use]
    pub fn make_louds_words(bits: &[bool]) -> Vec<u64> {
        let unit = 64;
        let mut words: Vec<u64> = Vec::with_capacity(bits.len().div_ceil(unit));
        let mut value: u64 = 0;
        let mut idx_in_unit = 0;
        for &b in bits {
            if b {
                value |= 1 << (unit - idx_in_unit - 1);
            }
            idx_in_unit += 1;
            if idx_in_unit == unit {
                words.push(value);
                value = 0;
                idx_in_unit = 0;
            }
        }
        if idx_in_unit != 0 {
            while idx_in_unit < unit {
                value |= 1 << (unit - idx_in_unit - 1);
                idx_in_unit += 1;
            }
            words.push(value);
        }
        words
    }

    #[must_use]
    pub fn make_louds_chars2_data(nodes2_characters: &[u8]) -> Vec<u8> {
        nodes2_characters.to_vec()
    }

    #[must_use]
    pub fn escaped_identifier(input_identifier: &str) -> String {
        if matches!(input_identifier, "user" | "memory" | "user_shortcuts") {
            return input_identifier.to_owned();
        }
        let mut chunks: Vec<String> = Vec::new();
        for scalar in input_identifier.chars() {
            if u32::from(scalar) <= 0xFFFF {
                chunks.push(format!("{:04X}", u32::from(scalar)));
            } else {
                let mut buffer = [0u16; 2];
                for cu in scalar.encode_utf16(&mut buffer) {
                    chunks.push(format!("{cu:04X}"));
                }
            }
        }
        format!("[{}]", chunks.join("_"))
    }

    pub fn write_louds(
        bits: &[bool],
        nodes2_characters: &[u8],
        louds_url: &Path,
        louds_chars2_url: &Path,
    ) -> io::Result<()> {
        let louds_data = Self::make_louds_data(bits);
        let chars_data = Self::make_louds_chars2_data(nodes2_characters);
        fs::write(louds_url, louds_data)?;
        fs::write(louds_chars2_url, chars_data)?;
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Swift の writeLoudstxt3ShardsAligned と同じ引数を同じ順で受ける"
    )]
    fn write_loudstxt3_shards_aligned(
        entries: &[&DicdataElement],
        id: &str,
        louds: &Louds,
        char2u8: &HashMap<Character, u8>,
        directory: &Path,
        shard_shift: u32,
        entries_per_shard: i64,
        local_mask: i64,
    ) -> io::Result<()> {
        let mut groups: Vec<(&str, Vec<&DicdataElement>)> = Vec::new();
        let mut group_index: HashMap<String, usize> = HashMap::new();
        for e in entries {
            let key = nfc(&e.ruby).into_owned();
            if let Some(&i) = group_index.get(&key) {
                if let Some((_, group)) = groups.get_mut(i) {
                    group.push(e);
                }
            } else {
                group_index.insert(key, groups.len());
                groups.push((e.ruby.as_str(), vec![e]));
            }
        }
        let mut shards: BTreeMap<i64, Vec<Loudstxt3Item>> = BTreeMap::new();
        for (ruby, elems) in &groups {
            let mut ids: Vec<u8> = Vec::new();
            let mut ok = true;
            for ch in characters(ruby) {
                if let Some(&v) = char2u8.get(&ch) {
                    ids.push(v);
                } else {
                    ok = false;
                    break;
                }
            }
            let (true, Some(node_index)) = (ok, louds.search_node_index(&ids)) else {
                continue;
            };
            let node_index = node_index as i64;
            let shard = node_index.checked_shr(shard_shift).unwrap_or(0);
            let local = (node_index & local_mask) as usize;
            let rows = elems
                .iter()
                .map(|e| Row {
                    word: e.word.clone(),
                    lcid: e.lcid,
                    rcid: e.rcid,
                    mid: e.mid,
                    score: e.value(),
                })
                .collect();
            shards
                .entry(shard)
                .or_default()
                .push((local, (*ruby).to_owned(), rows));
        }
        for (shard, items) in &shards {
            let url = directory.join(format!("{id}{shard}.loudstxt3"));
            Loudstxt3Builder::write_aligned(items, &url, to_entries_per_shard(entries_per_shard))?;
        }
        Ok(())
    }

    #[must_use]
    pub fn build_louds(
        entries: &[&DicdataElement],
        char2u8: &HashMap<Character, u8>,
    ) -> (Vec<bool>, Vec<u8>) {
        #[derive(Default)]
        struct Node {
            children: BTreeMap<u8, Node>,
        }

        fn key_to_chars(key: &str, char2u8: &HashMap<Character, u8>) -> Option<Vec<u8>> {
            characters(key)
                .iter()
                .map(|ch| char2u8.get(ch).copied())
                .collect()
        }

        let mut root = Node::default();
        for e in entries {
            let Some(chars) = key_to_chars(&e.ruby, char2u8) else {
                continue;
            };
            let mut node = &mut root;
            for c in chars {
                node = node.children.entry(c).or_default();
            }
        }
        let mut nodes2_characters: Vec<u8> = vec![0x0, 0x0];
        let mut bits: Vec<bool> = vec![true, false];
        let mut current: Vec<(u8, &Node)> = root.children.iter().map(|(k, v)| (*k, v)).collect();
        bits.extend(std::iter::repeat_n(true, current.len()));
        bits.push(false);
        while !current.is_empty() {
            let mut next: Vec<(u8, &Node)> = Vec::new();
            for (char, node) in &current {
                nodes2_characters.push(*char);
                let children: Vec<(u8, &Node)> =
                    node.children.iter().map(|(k, v)| (*k, v)).collect();
                bits.extend(std::iter::repeat_n(true, children.len()));
                bits.push(false);
                next.extend(children);
            }
            current = next;
        }
        (bits, nodes2_characters)
    }
}

#[expect(
    clippy::expect_used,
    reason = "Swift の Array(repeating:count:) は負の count で停止する"
)]
fn to_entries_per_shard(value: i64) -> usize {
    usize::try_from(value).expect("negative entriesPerShard")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub word: String,
    pub lcid: i64,
    pub rcid: i64,
    pub mid: i64,
    pub score: f32,
}

impl Row {
    #[must_use]
    pub fn new(word: impl Into<String>, lcid: i64, rcid: i64, mid: i64, score: f32) -> Self {
        Self {
            word: word.into(),
            lcid,
            rcid,
            mid,
            score,
        }
    }
}

pub struct Loudstxt3Builder;

pub type Loudstxt3Group = (String, Vec<Row>);
pub type Loudstxt3Item = (usize, String, Vec<Row>);

impl Loudstxt3Builder {
    #[must_use]
    pub fn is_valid_text(ruby: &str, word: &str) -> bool {
        !ruby.is_empty() && !contains_tab(ruby) && !contains_tab(word)
    }

    fn make_entry_binary(ruby: &str, rows: &[Row]) -> Vec<u8> {
        let rows: Vec<&Row> = rows
            .iter()
            .filter(|row| Self::is_valid_text(ruby, &row.word))
            .collect();
        let count = to_u16(rows.len() as i64);
        let mut data = count.to_le_bytes().to_vec();
        if rows.is_empty() {
            return data;
        }
        for row in &rows {
            data.extend(to_u16(row.lcid).to_le_bytes());
            data.extend(to_u16(row.rcid).to_le_bytes());
            data.extend(to_u16(row.mid).to_le_bytes());
            data.extend(row.score.to_le_bytes());
        }
        let mut text = ruby.to_owned();
        for row in &rows {
            text.push('\t');
            if !(row.word == ruby || nfc(&row.word) == nfc(ruby)) {
                text.push_str(&row.word);
            }
        }
        data.extend(text.as_bytes());
        data
    }

    #[must_use]
    pub fn make_binary(entries: &[Loudstxt3Group]) -> Vec<u8> {
        let lc = entries.len();
        let payloads: Vec<Vec<u8>> = entries
            .iter()
            .map(|(ruby, rows)| Self::make_entry_binary(ruby, rows))
            .collect();
        let mut result = to_u16(lc as i64).to_le_bytes().to_vec();
        let mut offset: u32 = 2 + to_u32(lc) * 4;
        for payload in &payloads {
            result.extend(offset.to_le_bytes());
            offset = offset.wrapping_add(to_u32(payload.len()));
        }
        for payload in &payloads {
            result.extend(payload);
        }
        result
    }

    pub fn write_aligned(
        items: &[Loudstxt3Item],
        url: &Path,
        entries_per_shard: usize,
    ) -> io::Result<()> {
        let mut payloads: Vec<Vec<u8>> = vec![0u16.to_le_bytes().to_vec(); entries_per_shard];
        for (local, ruby, rows) in items {
            if let Some(slot) = payloads.get_mut(*local) {
                *slot = Self::make_entry_binary(ruby, rows);
            }
        }
        let mut result = to_u16(entries_per_shard as i64).to_le_bytes().to_vec();
        let mut offset: u32 = 2 + to_u32(entries_per_shard) * 4;
        for payload in &payloads {
            result.extend(offset.to_le_bytes());
            offset = offset.wrapping_add(to_u32(payload.len()));
        }
        for payload in &payloads {
            result.extend(payload);
        }
        write_atomically(url, &result)
    }

    pub fn write_sequential_shards(
        entries: &[Loudstxt3Group],
        split: usize,
        url_provider: impl Fn(usize) -> std::path::PathBuf,
    ) -> io::Result<usize> {
        if split == 0 || entries.is_empty() {
            return Ok(0);
        }
        let mut file_index = 0;
        for chunk in entries.chunks(split) {
            let data = Self::make_binary(chunk);
            write_atomically(&url_provider(file_index), &data)?;
            file_index += 1;
        }
        Ok(file_index)
    }
}

fn contains_tab(s: &str) -> bool {
    s.contains('\t') && replacing_occurrences(s, "\t", "X") != s
}

fn write_atomically(url: &Path, data: &[u8]) -> io::Result<()> {
    crate::file_system::write_atomically(url, data)
}
