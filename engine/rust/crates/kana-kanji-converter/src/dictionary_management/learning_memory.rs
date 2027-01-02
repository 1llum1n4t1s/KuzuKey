use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use indexmap::IndexMap;
use swift_utils::data_utils::{FromNativeBytes, to_array};
use swift_utils::{Character, characters, nfc};

use super::data_structure::{DictionaryBuilder, Louds, Loudstxt3Builder, Row};
use super::dicdata_store::DicdataStore;
use super::entry::{CIDData, DicdataElement, DicdataElementMetadata, MIDData};
use super::learning_type::LearningType;
use super::trap::{at_mut, at_ref, to_u8, to_u32};
use crate::PValue;

const METADATA_SIZE: usize = 5;

const SAVE_THREADS: usize = 4;

fn run_parallel(count: usize, task: impl Fn(usize) -> io::Result<()> + Sync) -> io::Result<()> {
    let next = AtomicUsize::new(0);
    let failure: Mutex<Option<(usize, io::Error)>> = Mutex::new(None);
    let work = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            if index >= count {
                break;
            }
            if let Err(error) = task(index) {
                let mut first = failure.lock().unwrap_or_else(PoisonError::into_inner);
                if first.as_ref().is_none_or(|(other, _)| index < *other) {
                    *first = Some((index, error));
                }
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..SAVE_THREADS.min(count) {
            let _ = std::thread::Builder::new().spawn_scoped(scope, work);
        }
        work();
    });
    failure
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
        .map_or(Ok(()), |(_, error)| Err(error))
}

#[derive(Clone, Copy, Debug)]
struct MetadataElement {
    last_used_day: u16,
    last_updated_day: u16,
    count: u8,
}

impl MetadataElement {
    fn new(day: u16, count: u8) -> Self {
        Self {
            last_used_day: day,
            last_updated_day: day,
            count,
        }
    }
}

impl FromNativeBytes for MetadataElement {
    const SIZE: usize = METADATA_SIZE;

    fn from_ne_slice(bytes: &[u8]) -> Option<Self> {
        let [a, b, c, d, e] = *bytes else {
            return None;
        };
        Some(Self {
            last_used_day: u16::from_ne_bytes([a, b]),
            last_updated_day: u16::from_ne_bytes([c, d]),
            count: e,
        })
    }
}

#[derive(Debug)]
pub enum LearningMemoryError {
    PauseFileExist,
    Io(io::Error),
    Interrupted(io::Error),
}

impl From<io::Error> for LearningMemoryError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl std::fmt::Display for LearningMemoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PauseFileExist => write!(f, "pause file exists"),
            Self::Io(error) | Self::Interrupted(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for LearningMemoryError {}

struct MetadataBlock {
    metadata: Vec<MetadataElement>,
}

impl MetadataBlock {
    fn make_binary(&self) -> Vec<u8> {
        let mut data = Vec::new();
        data.push(to_u8(self.metadata.len()));
        for element in &self.metadata {
            data.extend_from_slice(&element.last_used_day.to_ne_bytes());
            data.extend_from_slice(&element.last_used_day.to_ne_bytes());
            data.push(element.count);
        }
        data
    }
}

struct DataBlock {
    ruby: String,
    data: Vec<Row>,
}

impl DataBlock {
    fn new(dicdata: &[DicdataElement]) -> Self {
        let mut ruby = String::new();
        let mut data = Vec::new();
        for element in dicdata {
            if ruby.is_empty() {
                ruby.clone_from(&element.ruby);
            }
            data.push(Row::new(
                element.word.clone(),
                element.lcid,
                element.rcid,
                element.mid,
                element.value(),
            ));
        }
        Self { ruby, data }
    }
}

fn same_string(a: &str, b: &str) -> bool {
    nfc(a) == nfc(b)
}

pub struct LongTermLearningMemory;

impl LongTermLearningMemory {
    fn pause_file_url(directory_url: &Path) -> PathBuf {
        directory_url.join(".pause")
    }

    fn louds_file_url(as_temporary_file: bool, directory_url: &Path) -> PathBuf {
        directory_url.join(if as_temporary_file {
            "memory.louds.2"
        } else {
            "memory.louds"
        })
    }

    fn metadata_file_url(as_temporary_file: bool, directory_url: &Path) -> PathBuf {
        directory_url.join(if as_temporary_file {
            "memory.memorymetadata.2"
        } else {
            "memory.memorymetadata"
        })
    }

    fn louds_chars_file_url(as_temporary_file: bool, directory_url: &Path) -> PathBuf {
        directory_url.join(if as_temporary_file {
            "memory.loudschars2.2"
        } else {
            "memory.loudschars2"
        })
    }

    fn loudstxt3_file_url(value: usize, as_temporary_file: bool, directory_url: &Path) -> PathBuf {
        if as_temporary_file {
            directory_url.join(format!("memory{value}.loudstxt3.2"))
        } else {
            directory_url.join(format!("memory{value}.loudstxt3"))
        }
    }

    fn file_exist(url: &Path) -> bool {
        url.exists()
    }

    fn remove_item(url: &Path) -> io::Result<()> {
        crate::file_system::remove_item(url)
    }

    fn contents_of_directory(directory_url: &Path) -> io::Result<Vec<PathBuf>> {
        let mut paths = fs::read_dir(directory_url)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<Vec<_>>>()?;
        paths.sort();
        Ok(paths)
    }

    fn overwrite(from_url: &Path, to_url: &Path) -> io::Result<()> {
        let _ = Self::remove_item(to_url);
        crate::file_system::copy_item(from_url, to_url)?;
        crate::file_system::sync_file(to_url)
    }

    #[must_use]
    pub fn memory_collapsed(directory_url: &Path) -> bool {
        Self::file_exist(&Self::pause_file_url(directory_url))
    }

    pub const TXT_FILE_SPLIT: usize = DictionaryBuilder::ENTRIES_PER_SHARD;

    fn value_for_data(metadata: &MetadataElement, dicdata: &DicdataElement) -> PValue {
        let d = 1.0 - f64::from(metadata.count) / 255.0;
        let ruby_count = characters(&dicdata.ruby).len() as f64;
        (-1.0 - 4.0 / ruby_count - 3.0 * d.powf(3.0)) as PValue
    }

    fn count_of(learned: &DicdataElement) -> f64 {
        let ruby_count = characters(&learned.ruby).len() as f64;
        let d = (-1.0 - 4.0 / ruby_count - f64::from(learned.value())) / 3.0;
        (255.0 * (1.0 - d.cbrt())).round()
    }

    pub(super) fn one_off_katakana(learned: &[&DicdataElement]) -> Vec<bool> {
        let katakana = |data: &DicdataElement| {
            data.word
                .chars()
                .filter(|c| matches!(c, 'ァ'..='ヴ' | 'ｦ'..='ﾝ'))
                .count()
        };
        let mut seen = HashSet::new();
        let mut words: HashMap<&str, Vec<(&DicdataElement, f64)>> = HashMap::new();
        for &data in learned {
            if !seen.insert((data, data.base_value.to_bits(), data.adjust.to_bits())) {
                continue;
            }
            let same = words.entry(&data.ruby).or_default();
            let count = Self::count_of(data);
            let found = same.iter_mut().find(|(word, _)| {
                TemporalLearningMemoryTrie::same_dicdata_if_ruby_is_equal(word, data)
            });
            match found {
                Some(found) => found.1 += count,
                None => same.push((data, count)),
            }
        }
        learned
            .iter()
            .map(|data| {
                let letters = katakana(data);
                let same = words.get(data.ruby.as_str()).map_or(&[][..], Vec::as_slice);
                let mut repeated = same.iter().filter(|(_, count)| *count >= 2.0);
                letters > 0
                    && repeated.clone().all(|(word, _)| word.word != data.word)
                    && repeated.any(|(word, _)| katakana(word) < letters)
            })
            .collect()
    }

    pub fn remove_stale_shards(directory_url: &Path) -> io::Result<bool> {
        if Self::file_exist(&Self::pause_file_url(directory_url)) {
            return Ok(false);
        }
        let files = Self::contents_of_directory(directory_url)?;
        let temporaries = Self::remove_files(
            files
                .iter()
                .filter(|file| Self::is_leftover_temporary(file)),
        );
        let Some(entry_count) = Self::written_entry_count(directory_url) else {
            return temporaries.map(|()| false);
        };
        let shard_count = entry_count.div_ceil(Self::TXT_FILE_SPLIT);
        let mut stale = Vec::new();
        for file in files {
            let number = file
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix("memory"))
                .and_then(|rest| {
                    rest.strip_suffix(".loudstxt3")
                        .or_else(|| rest.strip_suffix(".loudstxt3.2"))
                });
            let is_stale = number.is_some_and(|number| {
                number
                    .parse::<usize>()
                    .is_ok_and(|value| value >= shard_count && value.to_string() == number)
            });
            if is_stale {
                stale.push(file);
            }
        }
        if stale.is_empty() || !Self::shards_match(directory_url, entry_count) {
            return temporaries.map(|()| false);
        }
        temporaries.and(Self::remove_files(&stale))?;
        Ok(true)
    }

    fn remove_files<'a>(files: impl IntoIterator<Item = &'a PathBuf>) -> io::Result<()> {
        let mut result = Ok(());
        for file in files {
            match Self::remove_item(file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    result = result.and(Err(error));
                }
                _ => {}
            }
        }
        result
    }

    fn is_memory_file(name: &str) -> bool {
        const SUFFIXES: [&str; 4] = [".loudstxt3", ".loudschars2", ".memorymetadata", ".louds"];
        let written = name.strip_suffix(".2").unwrap_or(name);
        SUFFIXES.iter().any(|suffix| written.ends_with(suffix))
            || name.ends_with("learningMemory.txt")
    }

    fn is_leftover_temporary(file: &Path) -> bool {
        let is_number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        file.file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("memory")?.strip_suffix(".tmp"))
            .and_then(|name| name.rsplit_once('.'))
            .and_then(|(name, count)| Some((name.rsplit_once('.')?, count)))
            .is_some_and(|((name, process), count)| {
                is_number(process) && is_number(count) && Self::is_memory_file(name)
            })
    }

    fn written_entry_count(directory_url: &Path) -> Option<usize> {
        let metadata = fs::read(Self::metadata_file_url(false, directory_url)).ok()?;
        Some(u32::from_ne_bytes(*metadata.first_chunk::<4>()?) as usize)
    }

    fn shards_match(directory_url: &Path, entry_count: usize) -> bool {
        let split = Self::TXT_FILE_SPLIT;
        entry_count > 0
            && (0..entry_count.div_ceil(split)).all(|index| {
                fs::read(Self::loudstxt3_file_url(index, false, directory_url)).is_ok_and(|data| {
                    Louds::loudstxt3_entry_count(&data)
                        == Some(split.min(entry_count - index * split))
                })
            })
    }

    pub fn reset(directory_url: &Path) -> io::Result<()> {
        let files = match Self::contents_of_directory(directory_url) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            files => files?,
        };
        match Self::remove_item(&Self::pause_file_url(directory_url)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        Self::remove_files(files.iter().filter(|file| {
            Self::is_memory_file(&file.to_string_lossy()) || Self::is_leftover_temporary(file)
        }))
    }

    fn read_if_exists(url: &Path) -> io::Result<Option<Vec<u8>>> {
        match fs::read(url) {
            Ok(data) => Ok(Some(data)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn merge(
        temp_trie: TemporalLearningMemoryTrie,
        forget_targets: &[DicdataElement],
        same_reading: bool,
        directory_url: &Path,
        max_memory_count: i64,
        char2_u8: &HashMap<Character, u8>,
        today: impl FnOnce() -> Option<u16>,
    ) -> Result<(), LearningMemoryError> {
        if Self::file_exist(&Self::pause_file_url(directory_url)) {
            swift_utils::debug!(
                "LongTermLearningMemory merge collapsion detected, trying recovery..."
            );
            Self::overwrite_temp_files(directory_url, None, None, None, None, true)?;
        }
        if char2_u8.is_empty() {
            return Err(LearningMemoryError::Io(io::Error::new(
                io::ErrorKind::InvalidData,
                "character table is empty",
            )));
        }

        let today = today();
        let mut new_trie = temp_trie;
        let lt_metadata = Self::read_if_exists(&Self::metadata_file_url(false, directory_url))?
            .unwrap_or_else(|| vec![0, 0, 0, 0]);
        let mut metadata_offset = 0_usize;
        let entry_count = match lt_metadata.first_chunk::<4>() {
            Some(bytes) => u32::from_ne_bytes(*bytes),
            None => 0,
        };
        metadata_offset += 4;
        let entry_count = entry_count as usize;

        let forget_target_words: HashSet<String> = forget_targets
            .iter()
            .map(|element| nfc(&element.word).into_owned())
            .collect();
        let split = Self::TXT_FILE_SPLIT;
        'shards: for loudstxt_index in 0..entry_count.div_ceil(split) {
            let url = Self::loudstxt3_file_url(loudstxt_index, false, directory_url);
            let loudstxt_data = Self::read_if_exists(&url)?.unwrap_or_default();
            let count = split.min(entry_count - loudstxt_index * split);
            let has_valid_header = Louds::loudstxt3_entry_count(&loudstxt_data) == Some(count);
            for i in 0..count {
                if metadata_offset >= lt_metadata.len() {
                    break 'shards;
                }
                let item_count = lt_metadata
                    .get(metadata_offset)
                    .copied()
                    .map_or(0, usize::from);
                metadata_offset += 1;
                if item_count > (lt_metadata.len() - metadata_offset) / METADATA_SIZE {
                    break 'shards;
                }
                let metadata: Vec<MetadataElement> = lt_metadata
                    .get(metadata_offset..metadata_offset + item_count * METADATA_SIZE)
                    .map(to_array::<MetadataElement>)
                    .unwrap_or_default();
                metadata_offset += item_count * METADATA_SIZE;

                if !has_valid_header {
                    continue;
                }
                let elements = Louds::parse_loudstxt3_binary(
                    &loudstxt_data,
                    &[i64::try_from(i).unwrap_or(i64::MAX)],
                );
                if elements.len() != metadata.len() {
                    continue;
                }
                let Some(ruby) = elements.first().map(|element| element.ruby.clone()) else {
                    continue;
                };
                let Some(chars) = LearningManager::key_to_chars(&ruby, char2_u8) else {
                    continue;
                };
                let mut new_dicdata: Vec<DicdataElement> = Vec::new();
                let mut new_metadata: Vec<MetadataElement> = Vec::new();
                for (dicdata_element, metadata_element) in elements.into_iter().zip(metadata) {
                    if forget_target_words.contains(nfc(&dicdata_element.word).as_ref())
                        && (!same_reading
                            || forget_targets.iter().any(|target| {
                                same_string(&target.word, &dicdata_element.word)
                                    && same_string(&target.ruby, &ruby)
                            }))
                    {
                        continue;
                    }
                    if !same_string(&ruby, &dicdata_element.ruby) {
                        continue;
                    }
                    let mut metadata_element = metadata_element;
                    let today = today.filter(|&today| {
                        today >= metadata_element.last_updated_day
                            && today >= metadata_element.last_used_day
                    });
                    if let Some(today) = today {
                        if today - metadata_element.last_used_day >= 128 {
                            continue;
                        }
                        while today - metadata_element.last_updated_day > 32 {
                            metadata_element.count >>= 1;
                            metadata_element.last_updated_day += 32;
                        }
                    }
                    let mut dicdata_element = dicdata_element;
                    if metadata_element.count == 0 {
                        continue;
                    }
                    dicdata_element.base_value =
                        Self::value_for_data(&metadata_element, &dicdata_element);
                    new_dicdata.push(dicdata_element);
                    new_metadata.push(metadata_element);
                }
                new_trie.append(new_dicdata, &chars, new_metadata);
            }
            if i64::try_from(new_trie.dicdata.len()).unwrap_or(i64::MAX) > max_memory_count {
                break;
            }
        }
        Self::update(&new_trie, directory_url)
    }

    fn kept_data_indices(data_indices: &[usize], metadata: &[MetadataElement]) -> Vec<usize> {
        const LIMIT: usize = u8::MAX as usize;
        if data_indices.len() <= LIMIT {
            return data_indices.to_vec();
        }
        let mut order: Vec<(usize, usize)> = data_indices.iter().copied().enumerate().collect();
        order.sort_by_key(|&(_, index)| {
            let element = at_ref(metadata, index);
            Reverse((element.last_used_day, element.count))
        });
        order.truncate(LIMIT);
        order.sort_unstable_by_key(|&(position, _)| position);
        order.into_iter().map(|(_, index)| index).collect()
    }

    pub fn update(
        trie: &TemporalLearningMemoryTrie,
        directory_url: &Path,
    ) -> Result<(), LearningMemoryError> {
        if Self::file_exist(&Self::pause_file_url(directory_url)) {
            return Err(LearningMemoryError::PauseFileExist);
        }

        let mut nodes2_characters: Vec<u8> = vec![0x0, 0x0];
        let mut dicdata: Vec<DataBlock> = vec![DataBlock::new(&[]), DataBlock::new(&[])];
        let mut metadata: Vec<MetadataBlock> = vec![
            MetadataBlock {
                metadata: Vec::new(),
            },
            MetadataBlock {
                metadata: Vec::new(),
            },
        ];
        let mut bits: Vec<bool> = vec![true, false];
        let mut current_nodes: Vec<(u8, usize)> = trie.sorted_children(0);
        bits.extend(std::iter::repeat_n(true, current_nodes.len()));
        bits.push(false);
        while !current_nodes.is_empty() {
            for &(character, node_index) in &current_nodes {
                let node = trie.node(node_index);
                nodes2_characters.push(character);
                let kept = Self::kept_data_indices(&node.data_indices, &trie.metadata);
                let elements: Vec<DicdataElement> = kept
                    .iter()
                    .map(|&index| at_ref(&trie.dicdata, index).clone())
                    .collect();
                dicdata.push(DataBlock::new(&elements));
                metadata.push(MetadataBlock {
                    metadata: kept
                        .iter()
                        .map(|&index| *at_ref(&trie.metadata, index))
                        .collect(),
                });
                bits.extend(std::iter::repeat_n(true, node.children.len()));
                bits.push(false);
            }
            current_nodes = current_nodes
                .iter()
                .flat_map(|&(_, node_index)| trie.sorted_children(node_index))
                .collect();
        }

        let louds_file_temp = Self::louds_file_url(true, directory_url);
        let louds_chars_file_temp = Self::louds_chars_file_url(true, directory_url);
        DictionaryBuilder::write_louds(
            &bits,
            &nodes2_characters,
            &louds_file_temp,
            &louds_chars_file_temp,
        )?;
        let metadata_file_temp = Self::metadata_file_url(true, directory_url);
        {
            let mut result = to_u32(metadata.len()).to_ne_bytes().to_vec();
            for block in &metadata {
                result.extend(block.make_binary());
            }
            crate::file_system::write_data(&metadata_file_temp, &result)?;
        }

        let loudstxt3_file_count = {
            let entries: Vec<(String, Vec<Row>)> = dicdata
                .into_iter()
                .map(|line| (line.ruby, line.data))
                .collect();
            Loudstxt3Builder::write_sequential_shards(&entries, Self::TXT_FILE_SPLIT, |index| {
                Self::loudstxt3_file_url(index, true, directory_url)
            })?
        };

        let mut temporary_files = vec![
            louds_file_temp.clone(),
            louds_chars_file_temp.clone(),
            metadata_file_temp.clone(),
        ];
        temporary_files.extend(
            (0..loudstxt3_file_count).map(|i| Self::loudstxt3_file_url(i, true, directory_url)),
        );
        run_parallel(temporary_files.len(), |index| {
            temporary_files
                .get(index)
                .map_or(Ok(()), |file| crate::file_system::sync_file(file))
        })?;

        let pause = Self::pause_file_url(directory_url);
        crate::file_system::write_data(&pause, &[])
            .and_then(|()| {
                Self::overwrite_temp_files(
                    directory_url,
                    Some(&louds_file_temp),
                    Some(&louds_chars_file_temp),
                    Some(&metadata_file_temp),
                    Some(loudstxt3_file_count),
                    true,
                )
            })
            .map_err(|error| {
                if Self::file_exist(&pause) {
                    LearningMemoryError::Interrupted(error)
                } else {
                    LearningMemoryError::Io(error)
                }
            })
    }

    fn overwrite_temp_files(
        directory_url: &Path,
        louds_file_temp: Option<&Path>,
        louds_chars_file_temp: Option<&Path>,
        metadata_file_temp: Option<&Path>,
        loudstxt3_file_count: Option<usize>,
        removing_read2_file: bool,
    ) -> io::Result<()> {
        let default_louds_chars = Self::louds_chars_file_url(true, directory_url);
        let default_metadata = Self::metadata_file_url(true, directory_url);
        let mut copies = vec![
            (
                louds_chars_file_temp
                    .unwrap_or(&default_louds_chars)
                    .to_path_buf(),
                Self::louds_chars_file_url(false, directory_url),
            ),
            (
                metadata_file_temp
                    .unwrap_or(&default_metadata)
                    .to_path_buf(),
                Self::metadata_file_url(false, directory_url),
            ),
        ];
        if let Some(count) = loudstxt3_file_count {
            copies.extend((0..count).map(|i| {
                (
                    Self::loudstxt3_file_url(i, true, directory_url),
                    Self::loudstxt3_file_url(i, false, directory_url),
                )
            }));
            run_parallel(copies.len(), |index| {
                copies
                    .get(index)
                    .map_or(Ok(()), |(from, to)| Self::overwrite(from, to))
            })?;
        } else {
            for (from, to) in &copies {
                Self::overwrite(from, to)?;
            }
            for file in Self::contents_of_directory(directory_url)? {
                let path = file.to_string_lossy().into_owned();
                if let Some(target) = path.strip_suffix(".loudstxt3.2") {
                    Self::overwrite(&file, Path::new(&format!("{target}.loudstxt3")))?;
                }
            }
        }
        let default_louds = Self::louds_file_url(true, directory_url);
        Self::overwrite(
            louds_file_temp.unwrap_or(&default_louds),
            &Self::louds_file_url(false, directory_url),
        )?;
        if removing_read2_file {
            Self::remove_item(&Self::pause_file_url(directory_url))?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
struct Node {
    data_indices: Vec<usize>,
    children: IndexMap<u8, usize>,
}

#[derive(Clone, Debug)]
pub struct TemporalLearningMemoryTrie {
    nodes: Vec<Node>,
    dicdata: Vec<DicdataElement>,
    metadata: Vec<MetadataElement>,
}

impl Default for TemporalLearningMemoryTrie {
    fn default() -> Self {
        Self::new()
    }
}

impl TemporalLearningMemoryTrie {
    #[must_use]
    pub fn new() -> Self {
        Self {
            nodes: vec![Node::default()],
            dicdata: Vec::new(),
            metadata: Vec::new(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.dicdata.is_empty()
    }

    fn node(&self, index: usize) -> &Node {
        at_ref(&self.nodes, index)
    }

    fn node_mut(&mut self, index: usize) -> &mut Node {
        at_mut(&mut self.nodes, index)
    }

    fn sorted_children(&self, index: usize) -> Vec<(u8, usize)> {
        let mut children: Vec<(u8, usize)> = self
            .node(index)
            .children
            .iter()
            .map(|(&key, &value)| (key, value))
            .collect();
        children.sort_by_key(|&(key, _)| key);
        children
    }

    fn find_or_create_node(&mut self, chars: &[u8]) -> usize {
        let mut index = 0;
        for &char in chars {
            if let Some(&next_index) = self.node(index).children.get(&char) {
                index = next_index;
            } else {
                let next_index = self.nodes.len();
                self.node_mut(index).children.insert(char, next_index);
                self.nodes.push(Node::default());
                index = next_index;
            }
        }
        index
    }

    fn append(
        &mut self,
        dicdata: Vec<DicdataElement>,
        chars: &[u8],
        metadata: Vec<MetadataElement>,
    ) {
        debug_assert_eq!(
            dicdata.len(),
            metadata.len(),
            "count of dicdata and metadata do not match"
        );
        let index = self.find_or_create_node(chars);
        for (dicdata_element, metadata_element) in dicdata.into_iter().zip(metadata) {
            let found = self.node(index).data_indices.iter().copied().find(|&i| {
                Self::same_dicdata_if_ruby_is_equal(at_ref(&self.dicdata, i), &dicdata_element)
            });
            if let Some(data_index) = found {
                let current = at_mut(&mut self.metadata, data_index);
                current.last_used_day = current.last_used_day.max(metadata_element.last_used_day);
                current.last_updated_day = current
                    .last_updated_day
                    .max(metadata_element.last_updated_day);
                current.count += (u8::MAX - current.count).min(metadata_element.count);
                let updated = *current;
                let target = at_mut(&mut self.dicdata, data_index);
                *target = dicdata_element;
                target.base_value = LongTermLearningMemory::value_for_data(&updated, target);
                target.metadata = DicdataElementMetadata::IS_LEARNED;
            } else {
                let data_index = self.dicdata.len();
                let mut dicdata_element = dicdata_element;
                dicdata_element.metadata = DicdataElementMetadata::IS_LEARNED;
                self.dicdata.push(dicdata_element);
                self.metadata.push(metadata_element);
                self.node_mut(index).data_indices.push(data_index);
            }
        }
    }

    fn same_dicdata_if_ruby_is_equal(left: &DicdataElement, right: &DicdataElement) -> bool {
        left.lcid == right.lcid && left.rcid == right.rcid && same_string(&left.word, &right.word)
    }

    pub fn memorize(&mut self, dicdata_element: &DicdataElement, chars: &[u8], day: u16) {
        if !Loudstxt3Builder::is_valid_text(&dicdata_element.ruby, &dicdata_element.word) {
            return;
        }
        let dicdata_element = &DicdataElement {
            lcid: CIDData::base(dicdata_element.lcid),
            rcid: CIDData::base(dicdata_element.rcid),
            ..dicdata_element.clone()
        };
        let index = self.find_or_create_node(chars);
        let found = self.node(index).data_indices.iter().copied().find(|&i| {
            Self::same_dicdata_if_ruby_is_equal(at_ref(&self.dicdata, i), dicdata_element)
        });
        if let Some(data_index) = found {
            let current = at_mut(&mut self.metadata, data_index);
            current.count += (u8::MAX - current.count).min(1);
            current.last_used_day = day;
            let updated = *current;
            let target = at_mut(&mut self.dicdata, data_index);
            target.adjust = LongTermLearningMemory::value_for_data(&updated, dicdata_element)
                - dicdata_element.base_value;
            target.metadata = DicdataElementMetadata::IS_LEARNED;
        } else {
            let data_index = self.dicdata.len();
            let mut dicdata_element = dicdata_element.clone();
            let metadata_element = MetadataElement::new(day, 1);
            dicdata_element.adjust =
                LongTermLearningMemory::value_for_data(&metadata_element, &dicdata_element)
                    - dicdata_element.base_value;
            dicdata_element.metadata = DicdataElementMetadata::IS_LEARNED;
            self.dicdata.push(dicdata_element);
            self.metadata.push(metadata_element);
            self.node_mut(index).data_indices.push(data_index);
        }
    }

    pub fn forget(&mut self, dicdata_element: &DicdataElement, chars: &[u8]) -> bool {
        let mut index = 0;
        for char in chars {
            if let Some(&next_index) = self.node(index).children.get(char) {
                index = next_index;
            } else {
                return false;
            }
        }
        let dicdata = &self.dicdata;
        let node = at_mut(&mut self.nodes, index);
        node.data_indices
            .retain(|&i| !same_string(&at_ref(dicdata, i).word, &dicdata_element.word));
        true
    }

    #[must_use]
    pub fn perfect_match(&self, chars: &[u8]) -> Vec<DicdataElement> {
        let mut index = 0;
        for char in chars {
            if let Some(&next_index) = self.node(index).children.get(char) {
                index = next_index;
            } else {
                return Vec::new();
            }
        }
        self.node(index)
            .data_indices
            .iter()
            .map(|&i| at_ref(&self.dicdata, i).clone())
            .collect()
    }

    #[must_use]
    pub fn moving_toward_prefix_search(
        &self,
        chars: &[u8],
        depth: Range<usize>,
    ) -> (IndexMap<usize, Vec<DicdataElement>>, usize) {
        let mut index = 0;
        let mut available_max_index = 0;
        let mut indices: IndexMap<usize, Vec<usize>> = IndexMap::new();
        for (offset, char) in chars.iter().enumerate() {
            if let Some(&next_index) = self.node(index).children.get(char) {
                available_max_index = index;
                index = next_index;
                if depth.contains(&offset) {
                    indices.insert(offset, self.node(index).data_indices.clone());
                }
            } else {
                return (self.map_values(indices), available_max_index);
            }
        }
        (self.map_values(indices), available_max_index)
    }

    fn map_values(
        &self,
        indices: IndexMap<usize, Vec<usize>>,
    ) -> IndexMap<usize, Vec<DicdataElement>> {
        indices
            .into_iter()
            .map(|(offset, items)| {
                (
                    offset,
                    items
                        .into_iter()
                        .map(|i| at_ref(&self.dicdata, i).clone())
                        .collect(),
                )
            })
            .collect()
    }

    #[must_use]
    pub fn prefix_match(&self, chars: &[u8]) -> Vec<DicdataElement> {
        let mut index = 0;
        for char in chars {
            if let Some(&next_index) = self.node(index).children.get(char) {
                index = next_index;
            } else {
                return Vec::new();
            }
        }
        let mut node_indices: Vec<usize> = self.node(index).children.values().copied().collect();
        let mut indices: Vec<usize> = self.node(index).data_indices.clone();
        while let Some(index) = node_indices.pop() {
            node_indices.extend(self.node(index).children.values().copied());
            indices.extend(self.node(index).data_indices.iter().copied());
        }
        indices
            .into_iter()
            .map(|i| at_ref(&self.dicdata, i).clone())
            .collect()
    }

    #[must_use]
    pub fn prefix_match_options(
        &self,
        char_options: &[Vec<u8>],
        max_count: i64,
    ) -> Vec<DicdataElement> {
        let Ok(max_count) = usize::try_from(max_count) else {
            return Vec::new();
        };
        if max_count == 0 {
            return Vec::new();
        }
        let mut matching_nodes = vec![0_usize];
        for options in char_options {
            matching_nodes = matching_nodes
                .iter()
                .flat_map(|&parent| {
                    options
                        .iter()
                        .filter_map(move |option| self.node(parent).children.get(option).copied())
                })
                .collect();
            if matching_nodes.is_empty() {
                return Vec::new();
            }
        }
        let mut indices: Vec<usize> = matching_nodes
            .iter()
            .flat_map(|&node| self.node(node).data_indices.iter().copied())
            .take(max_count)
            .collect();
        let mut pending: Vec<usize> = matching_nodes
            .iter()
            .flat_map(|&node| self.node(node).children.values().copied())
            .collect();
        while indices.len() < max_count {
            let Some(index) = pending.pop() else {
                break;
            };
            let remaining = max_count - indices.len();
            indices.extend(
                self.node(index)
                    .data_indices
                    .iter()
                    .copied()
                    .take(remaining),
            );
            pending.extend(self.node(index).children.values().copied());
        }
        indices
            .into_iter()
            .map(|i| at_ref(&self.dicdata, i).clone())
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LearningConfig {
    pub learning_type: LearningType,
    pub max_memory_count: i64,
    pub memory_url: Option<PathBuf>,
}

impl Default for LearningConfig {
    fn default() -> Self {
        Self {
            learning_type: LearningType::Nothing,
            max_memory_count: 0,
            memory_url: None,
        }
    }
}

pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

#[must_use]
pub fn system_clock() -> Clock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |duration| duration.as_secs_f64())
    })
}

pub struct LearningManager {
    pub char2_u8: HashMap<Character, u8>,
    temporary_memory: TemporalLearningMemoryTrie,
    config: LearningConfig,
    memory_collapsed: bool,
    clock: Clock,
    pub(super) counts_once: bool,
    pub(crate) ignored: bool,
    pub(super) reading_values: HashMap<String, Option<(PValue, String)>>,
    pub(super) unread_char2_u8: Option<PathBuf>,
}

impl LearningManager {
    pub(super) fn reread_char2_u8(&mut self) -> bool {
        let Some(url) = self.unread_char2_u8.take() else {
            return false;
        };
        let failures = crate::file_system::read_failures();
        let char2_u8 = Self::update_char2_int8(&url, false);
        if failures != crate::file_system::read_failures() {
            self.unread_char2_u8 = Some(url);
        }
        let read = !char2_u8.is_empty();
        if read {
            self.char2_u8 = char2_u8;
        }
        read
    }

    fn update_char2_int8(bundle_url: &Path, wait: bool) -> HashMap<Character, u8> {
        let path = bundle_url.join("louds/charID.chid");
        match crate::file_system::retry_read(wait, || {
            crate::file_system::read_to_string_utf8(&path)
        }) {
            Ok(string) => DictionaryBuilder::char_id_map(&string),
            Err(error) => {
                swift_utils::debug!(
                    "Error: louds/charID.chidが存在しません。このエラーは深刻ですが、テスト時には無視できる場合があります。Description:",
                    error
                );
                HashMap::new()
            }
        }
    }

    #[must_use]
    pub fn new(dictionary_url: &Path) -> Self {
        Self::with_clock(dictionary_url, system_clock())
    }

    #[must_use]
    pub fn with_clock(dictionary_url: &Path, clock: Clock) -> Self {
        let failures = crate::file_system::read_failures();
        let char2_u8 = Self::update_char2_int8(dictionary_url, true);
        let unread_char2_u8 =
            (failures != crate::file_system::read_failures()).then(|| dictionary_url.to_path_buf());
        Self {
            char2_u8,
            unread_char2_u8,
            temporary_memory: TemporalLearningMemoryTrie::new(),
            config: LearningConfig::default(),
            memory_collapsed: false,
            clock,
            counts_once: false,
            ignored: false,
            reading_values: HashMap::new(),
        }
    }

    #[must_use]
    pub fn today(&self) -> Option<u16> {
        let seconds = (self.clock)();
        if !seconds.is_finite() {
            return None;
        }
        u16::try_from(seconds.trunc() as i64 / 86_400)
            .ok()?
            .checked_sub(19_000)
    }

    #[must_use]
    pub fn key_to_chars(key: &str, char2_u8: &HashMap<Character, u8>) -> Option<Vec<u8>> {
        let mut chars = Vec::new();
        for character in characters(key) {
            chars.push(*char2_u8.get(&character)?);
        }
        Some(chars)
    }

    #[must_use]
    pub fn config(&self) -> &LearningConfig {
        &self.config
    }

    #[must_use]
    pub fn enabled(&self) -> bool {
        !self.memory_collapsed && self.uses_memory()
    }

    fn uses_memory(&self) -> bool {
        !self.ignored && self.config.learning_type.need_using_memory()
    }

    pub fn update_config(&mut self, new_config: LearningConfig) -> bool {
        if !new_config.learning_type.need_using_memory() {
            self.config = new_config;
            return false;
        }
        self.reading_values.clear();
        self.config = new_config.clone();

        let Some(memory_url) = new_config.memory_url.as_deref() else {
            return false;
        };
        self.memory_collapsed = LongTermLearningMemory::memory_collapsed(memory_url);
        if self.memory_collapsed && new_config.learning_type.need_using_memory() {
            let result = LongTermLearningMemory::merge(
                TemporalLearningMemoryTrie::new(),
                &[],
                false,
                memory_url,
                new_config.max_memory_count,
                &self.char2_u8,
                || self.today(),
            );
            if let Err(error) = result {
                swift_utils::debug!("automatic merge failed", error);
            }
            self.memory_collapsed = LongTermLearningMemory::memory_collapsed(memory_url);
        }

        match new_config.learning_type {
            LearningType::InputAndOutput | LearningType::OnlyOutput => {}
            LearningType::Nothing => {
                self.temporary_memory = TemporalLearningMemoryTrie::new();
            }
        }
        false
    }

    #[must_use]
    pub fn temporary_perfect_match(&self, char_ids: &[u8]) -> Vec<DicdataElement> {
        if !self.uses_memory() {
            return Vec::new();
        }
        self.temporary_memory.perfect_match(char_ids)
    }

    #[must_use]
    pub fn moving_toward_prefix_search_on_temporary_memory(
        &self,
        char_ids: &[u8],
        depth: Range<usize>,
    ) -> (IndexMap<usize, Vec<DicdataElement>>, usize) {
        if !self.uses_memory() {
            return (IndexMap::new(), 0);
        }
        self.temporary_memory
            .moving_toward_prefix_search(char_ids, depth)
    }

    #[must_use]
    pub fn temporary_prefix_match(&self, char_ids: &[u8]) -> Vec<DicdataElement> {
        if !self.uses_memory() {
            return Vec::new();
        }
        self.temporary_memory.prefix_match(char_ids)
    }

    #[must_use]
    pub fn temporary_prefix_match_options(
        &self,
        char_options: &[Vec<u8>],
        max_count: i64,
    ) -> Vec<DicdataElement> {
        if !self.uses_memory() {
            return Vec::new();
        }
        self.temporary_memory
            .prefix_match_options(char_options, max_count)
    }

    pub fn update(&mut self, data: &[DicdataElement]) {
        self.update_with_part(&[], data);
    }

    pub fn update_with_part(&mut self, data: &[DicdataElement], update_part: &[DicdataElement]) {
        if !self.config.learning_type.need_update_memory() {
            return;
        }
        self.reading_values.clear();
        let Some(day) = self.today() else {
            return;
        };
        for datum in update_part {
            if !DicdataStore::need_w_value_memory(datum) {
                continue;
            }
            let Some(chars) = Self::key_to_chars(&datum.ruby, &self.char2_u8) else {
                continue;
            };
            self.temporary_memory.memorize(datum, &chars, day);
        }

        if data.len() + update_part.len() == 1 {
            return;
        }
        let mut last_pair = None;
        {
            let mut first_clause: Option<DicdataElement> = None;
            let mut second_clause: Option<DicdataElement> = None;
            for (index, datum) in data.iter().chain(update_part).enumerate() {
                if let Some(mut new_first_clause) = first_clause.clone() {
                    if let Some(mut new_second_clause) = second_clause.clone() {
                        if DicdataStore::is_clause(new_first_clause.rcid, datum.lcid) {
                            if data.len() > index {
                                continue;
                            }
                            let element = Self::joined(&new_first_clause, &new_second_clause);
                            first_clause = second_clause.take();
                            second_clause = Some(datum.clone());
                            let Some(chars) = Self::key_to_chars(&element.ruby, &self.char2_u8)
                            else {
                                continue;
                            };
                            self.temporary_memory.memorize(&element, &chars, day);
                        } else {
                            new_second_clause.word.push_str(&datum.word);
                            new_second_clause.ruby.push_str(&datum.ruby);
                            new_second_clause.rcid = datum.rcid;
                            if DicdataStore::include_mm_value_calculation(datum) {
                                new_second_clause.mid = datum.mid;
                            }
                            new_second_clause.base_value += datum.base_value;
                            second_clause = Some(new_second_clause);
                        }
                    } else if DicdataStore::is_clause(new_first_clause.rcid, datum.lcid) {
                        second_clause = Some(datum.clone());
                    } else {
                        new_first_clause.word.push_str(&datum.word);
                        new_first_clause.ruby.push_str(&datum.ruby);
                        new_first_clause.rcid = datum.rcid;
                        if DicdataStore::include_mm_value_calculation(datum) {
                            new_first_clause.mid = datum.mid;
                        }
                        new_first_clause.base_value += datum.base_value;
                        first_clause = Some(new_first_clause);
                    }
                } else {
                    first_clause = Some(datum.clone());
                }
            }
            if let (Some(first_clause), Some(second_clause)) = (&first_clause, &second_clause) {
                let element = Self::joined(first_clause, second_clause);
                if let Some(chars) = Self::key_to_chars(&element.ruby, &self.char2_u8) {
                    self.temporary_memory.memorize(&element, &chars, day);
                    last_pair = Some(element);
                }
            }
        }
        let all: Vec<&DicdataElement> = data.iter().chain(update_part).collect();
        let mut value: PValue = 0.0;
        for element in &all {
            value += element.base_value;
        }
        let element = DicdataElement::new(
            all.iter()
                .map(|element| element.word.as_str())
                .collect::<String>(),
            all.iter()
                .map(|element| element.ruby.as_str())
                .collect::<String>(),
            all.first()
                .map_or(CIDData::一般名詞.cid(), |element| element.lcid),
            all.last()
                .map_or(CIDData::一般名詞.cid(), |element| element.rcid),
            all.last()
                .map_or(MIDData::一般.mid(), |element| element.mid),
            value,
            0.0,
            DicdataElementMetadata::EMPTY,
        );
        if self.counts_once
            && last_pair.is_some_and(|pair| {
                pair.ruby == element.ruby
                    && same_string(&pair.word, &element.word)
                    && CIDData::base(pair.lcid) == CIDData::base(element.lcid)
                    && CIDData::base(pair.rcid) == CIDData::base(element.rcid)
            })
        {
            return;
        }
        let Some(chars) = Self::key_to_chars(&element.ruby, &self.char2_u8) else {
            return;
        };
        self.temporary_memory.memorize(&element, &chars, day);
    }

    fn joined(first: &DicdataElement, second: &DicdataElement) -> DicdataElement {
        DicdataElement::new(
            format!("{}{}", first.word, second.word),
            format!("{}{}", first.ruby, second.ruby),
            first.lcid,
            first.rcid,
            second.mid,
            first.base_value + second.base_value,
            0.0,
            DicdataElementMetadata::EMPTY,
        )
    }

    pub fn forget_memory(&mut self, data: &[DicdataElement]) -> Result<(), LearningMemoryError> {
        self.forget(data, false)
    }

    pub fn forget_memory_of_reading(
        &mut self,
        data: &[DicdataElement],
    ) -> Result<(), LearningMemoryError> {
        self.forget(data, true)
    }

    fn forget(
        &mut self,
        data: &[DicdataElement],
        same_reading: bool,
    ) -> Result<(), LearningMemoryError> {
        if !self.config.learning_type.need_update_memory() {
            return Ok(());
        }
        self.reading_values.clear();
        for element in data {
            let Some(chars) = Self::key_to_chars(&element.ruby, &self.char2_u8) else {
                continue;
            };
            self.temporary_memory.forget(element, &chars);
        }
        let Some(memory_url) = self.config.memory_url.clone() else {
            return Ok(());
        };
        let result = LongTermLearningMemory::merge(
            self.temporary_memory.clone(),
            data,
            same_reading,
            &memory_url,
            self.config.max_memory_count,
            &self.char2_u8,
            || self.today(),
        );
        if matches!(result, Ok(()) | Err(LearningMemoryError::Interrupted(_))) {
            self.temporary_memory = TemporalLearningMemoryTrie::new();
        }
        self.memory_collapsed = LongTermLearningMemory::memory_collapsed(&memory_url);
        result
    }

    pub fn save(&mut self) -> Result<bool, LearningMemoryError> {
        let Some(memory_url) = self
            .config
            .memory_url
            .clone()
            .filter(|_| self.config.learning_type.need_update_memory())
        else {
            return Ok(false);
        };
        if self.temporary_memory.is_empty() && !self.memory_collapsed {
            return Ok(false);
        }
        self.reading_values.clear();
        let result = LongTermLearningMemory::merge(
            self.temporary_memory.clone(),
            &[],
            false,
            &memory_url,
            self.config.max_memory_count,
            &self.char2_u8,
            || self.today(),
        );
        if matches!(result, Ok(()) | Err(LearningMemoryError::Interrupted(_))) {
            self.temporary_memory = TemporalLearningMemoryTrie::new();
        }
        self.memory_collapsed = LongTermLearningMemory::memory_collapsed(&memory_url);
        result.map(|()| true)
    }

    pub fn remove_stale_files(&self) -> io::Result<bool> {
        match self.config.memory_url.as_deref() {
            Some(memory_url) if self.config.learning_type.need_update_memory() => {
                LongTermLearningMemory::remove_stale_shards(memory_url)
            }
            _ => Ok(false),
        }
    }

    pub fn reset_memory(&mut self) -> io::Result<()> {
        self.temporary_memory = TemporalLearningMemoryTrie::new();
        self.reading_values.clear();
        let Some(memory_url) = self.config.memory_url.as_deref() else {
            return Ok(());
        };
        let result = LongTermLearningMemory::reset(memory_url);
        self.memory_collapsed = LongTermLearningMemory::memory_collapsed(memory_url);
        result
    }
}
