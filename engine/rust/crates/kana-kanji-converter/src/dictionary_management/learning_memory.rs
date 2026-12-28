//! `DictionaryManagement/LearningMemory.swift`: 学習（長期記憶のファイル・一時記憶・`LearningManager`）。
//!
//! ファイルの形式・書き出しの順序は元のまま。壊れたファイルなどの扱いで外す所は DECISIONS.md（ADR-054・059〜061）。
//! 元が `Date()` から読む「今日」は、`LearningManager` が持つ時計（`Clock`）から読む（golden とテストで固定するため）。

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

/// `MemoryLayout<MetadataElement>.size`
const METADATA_SIZE: usize = 5;

/// 保存のときに、ファイルを並べて処理するスレッドの数の上限
const SAVE_THREADS: usize = 4;

/// `0..count` の `task` を、呼んだスレッドを含む最大 [`SAVE_THREADS`] 本で処理する。
/// 全部の終わりを待ち、番号が最も小さい失敗を返す。スレッドを作れなければ、残った本数（最少 1 本）で進める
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
            // 作れないときは、呼んだスレッドが残りを処理する
            let _ = std::thread::Builder::new().spawn_scoped(scope, work);
        }
        work();
    });
    failure
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner)
        .map_or(Ok(()), |(_, error)| Err(error))
}

/// `private struct MetadataElement`（ファイル上は 5 バイト: lastUsedDay・lastUpdatedDay（UInt16）・count（UInt8））。
#[derive(Clone, Copy, Debug)]
struct MetadataElement {
    last_used_day: u16,
    last_updated_day: u16,
    count: u8,
}

impl MetadataElement {
    /// `init(day:count:)`: `lastUsedDay` と `lastUpdatedDay` は同じ日になる。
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

/// 学習のファイルを読み書きするときのエラー。
#[derive(Debug)]
pub enum LearningMemoryError {
    /// `.pause`が存在するため更新を停止する場合（`UpdateError.pauseFileExist`）
    PauseFileExist,
    /// ファイルの読み書き・コピー・削除の失敗
    Io(io::Error),
    /// `.pause`を作った後の失敗。書く内容は`.2`にそろっていて、次の復旧で反映される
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

/// `MetadataBlock`
struct MetadataBlock {
    metadata: Vec<MetadataElement>,
}

impl MetadataBlock {
    fn make_binary(&self) -> Vec<u8> {
        let mut data = Vec::new();
        // エントリのカウントを1byteでエンコード
        data.push(to_u8(self.metadata.len()));
        for element in &self.metadata {
            // `lastUpdatedDay` は `lastUsedDay` と同じにして書く（`MetadataElement(day:count:)`）。
            data.extend_from_slice(&element.last_used_day.to_ne_bytes());
            data.extend_from_slice(&element.last_used_day.to_ne_bytes());
            data.push(element.count);
        }
        data
    }
}

/// `DataBlock`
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

/// `String ==`（Unicode の正規等価）
fn same_string(a: &str, b: &str) -> bool {
    nfc(a) == nfc(b)
}

/// 長期記憶用の構造体（`LongTermLearningMemory`）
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

    /// `FileManager.fileExists(atPath:)`
    fn file_exist(url: &Path) -> bool {
        url.exists()
    }

    /// `FileManager.removeItem(at:)`（ファイルもフォルダーも消す）
    fn remove_item(url: &Path) -> io::Result<()> {
        crate::file_system::remove_item(url)
    }

    /// `FileManager.contentsOfDirectory(at:)`: 名前の順（元は不定）で返す。
    fn contents_of_directory(directory_url: &Path) -> io::Result<Vec<PathBuf>> {
        let mut paths = fs::read_dir(directory_url)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<Vec<_>>>()?;
        paths.sort();
        Ok(paths)
    }

    /// 上書きする関数
    /// - `from_url`: 上書きする内容を持ったファイル。消去はされない。
    /// - `to_url`: 上書きされるファイル。元あったファイルは消去され、`from_url`の中身になる。
    fn overwrite(from_url: &Path, to_url: &Path) -> io::Result<()> {
        // これは成功してもしなくても良い（`try?`）
        let _ = Self::remove_item(to_url);
        // `copyItem` は先にファイルがあると失敗する。`.2`ファイルは残したままreplaceを実施する。
        crate::file_system::copy_item(from_url, to_url)?;
        // `.pause`を消す前に、コピーした中身をディスクへ確定させる
        crate::file_system::sync_file(to_url)
    }

    /// 学習が壊れた状態にあるか判定する関数
    #[must_use]
    pub fn memory_collapsed(directory_url: &Path) -> bool {
        Self::file_exist(&Self::pause_file_url(directory_url))
    }

    /// `txtFileSplit`
    pub const TXT_FILE_SPLIT: usize = DictionaryBuilder::ENTRIES_PER_SHARD;

    /// 出現数(`metadata.count`)と単語の長さ(`dicdata.ruby.count`)に基づいてvalueを決める。
    fn value_for_data(metadata: &MetadataElement, dicdata: &DicdataElement) -> PValue {
        let d = 1.0 - f64::from(metadata.count) / 255.0;
        let ruby_count = characters(&dicdata.ruby).len() as f64;
        (-1.0 - 4.0 / ruby_count - 3.0 * d.powf(3.0)) as PValue
    }

    /// [`Self::value_for_data`] の逆。覚えた語の点数から、確定した回数を求める
    fn count_of(learned: &DicdataElement) -> f64 {
        let ruby_count = characters(&learned.ruby).len() as f64;
        let d = (-1.0 - 4.0 / ruby_count - f64::from(learned.value())) / 3.0;
        (255.0 * (1.0 - d.cbrt())).round()
    }

    /// 1 度しか確定していないカタカナの語で、カタカナの少ない表記を 2 度以上確定しているもの。
    /// `learned` は覚えた語（点数を足す前のもの）。保存した分とまだ保存していない分の回数は合計する
    pub(super) fn one_off_katakana(learned: &[&DicdataElement]) -> Vec<bool> {
        let katakana = |data: &DicdataElement| {
            data.word
                .chars()
                .filter(|c| matches!(c, 'ァ'..='ヴ' | 'ｦ'..='ﾝ'))
                .count()
        };
        // まだ保存していない語は、検索の結果に同じものが 2 つ入る
        let mut seen = HashSet::new();
        // 読みごとの、語と確定した回数。同じ表記を別の品詞で覚えたものは、1 度の確定で両方に入るので分けて数える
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

    /// シャードが減った後に残る `memory{N}.loudstxt3` と `memory{N}.loudstxt3.2` を消す（本家に無い。ADR-052）。
    /// 保存とは別に呼ぶ。`.pause` があるとき（前の保存が終わっていない）と、今のシャード数を
    /// 書いた内容から確かめられないときは、何も消さない。消したファイルがあれば true を返す。
    ///
    /// # Errors
    /// フォルダーを読めないとき、またはファイルを消せないとき（残りは消してから返す）。
    pub fn remove_stale_shards(directory_url: &Path) -> io::Result<bool> {
        if Self::file_exist(&Self::pause_file_url(directory_url)) {
            return Ok(false);
        }
        let Some(entry_count) = Self::written_entry_count(directory_url) else {
            return Ok(false);
        };
        let shard_count = entry_count.div_ceil(Self::TXT_FILE_SPLIT);
        let mut stale = Vec::new();
        for file in Self::contents_of_directory(directory_url)? {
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
        // 余りはほとんど無いので、全シャードを読む確認は、あるときだけにする
        if stale.is_empty() || !Self::shards_match(directory_url, entry_count) {
            return Ok(false);
        }
        let mut removed = Ok(true);
        for file in stale {
            match fs::remove_file(&file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    removed = removed.and(Err(error));
                }
                _ => {}
            }
        }
        removed
    }

    /// `memory.memorymetadata` に書いてある件数
    fn written_entry_count(directory_url: &Path) -> Option<usize> {
        let metadata = fs::read(Self::metadata_file_url(false, directory_url)).ok()?;
        Some(u32::from_ne_bytes(*metadata.first_chunk::<4>()?) as usize)
    }

    /// 保存してある全シャードの件数が、`entry_count` と合うか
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

    /// 関連するファイルを全て削除する
    ///
    /// # Errors
    /// フォルダーを読めないとき、またはファイルを消せないとき（残りは消してから返す。
    /// ただし `.pause` を消せないときは、ほかも消さない）。
    /// フォルダーやファイルが無いのは失敗にしない。
    pub fn reset(directory_url: &Path) -> io::Result<()> {
        let files = match Self::contents_of_directory(directory_url) {
            // まだ何も覚えていない
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            files => files?,
        };
        // `.pause` を残して `.2` を消すと、復旧も保存もできなくなるので、先に消す（ADR-054）
        match Self::remove_item(&Self::pause_file_url(directory_url)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        // 全削除する。1 つ消せなくても、入力した語を含むほかのファイルは残さない
        let mut result = Ok(());
        for file in files {
            let path = file.to_string_lossy();
            if path.ends_with(".loudstxt3")
                || path.ends_with(".loudschars2")
                || path.ends_with(".memorymetadata")
                || path.ends_with(".louds")
                || path.ends_with(".loudstxt3.2")
                || path.ends_with(".loudschars2.2")
                || path.ends_with(".memorymetadata.2")
                || path.ends_with(".louds.2")
                || path.ends_with("learningMemory.txt")
            {
                match Self::remove_item(&file) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => {
                        result = result.and(Err(error));
                    }
                    _ => {}
                }
            }
        }
        result
    }

    /// ファイルが無ければ `None`
    fn read_if_exists(url: &Path) -> io::Result<Option<Vec<u8>>> {
        match fs::read(url) {
            Ok(data) => Ok(Some(data)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// 一時記憶と長期記憶の学習データをマージする
    ///
    /// `today` は元が `LearningManager.today` から読む「今日」。
    ///
    /// # Errors
    /// 復旧・読み込み・書き出しに失敗したとき。
    pub fn merge(
        temp_trie: TemporalLearningMemoryTrie,
        forget_targets: &[DicdataElement],
        same_reading: bool,
        directory_url: &Path,
        max_memory_count: i64,
        char2_u8: &HashMap<Character, u8>,
        today: impl FnOnce() -> Option<u16>,
    ) -> Result<(), LearningMemoryError> {
        // MARK: `.pause`ファイルが存在する場合、`merge`を行う前に`.2`ファイルの復活を試み、失敗した場合は`merge`を諦める。
        if Self::file_exist(&Self::pause_file_url(directory_url)) {
            swift_utils::debug!(
                "LongTermLearningMemory merge collapsion detected, trying recovery..."
            );
            Self::overwrite_temp_files(directory_url, None, None, None, None, true)?;
        }
        // 文字表を読めていないと全項目を捨て、空の学習を書いてしまう（ADR-054）
        if char2_u8.is_empty() {
            return Err(LearningMemoryError::Io(io::Error::new(
                io::ErrorKind::InvalidData,
                "character table is empty",
            )));
        }

        // MARK: ここで、前回のファイルの更新は問題なく成功していることが確認できる
        let today = today();
        let mut new_trie = temp_trie;
        // 構造:
        // dataCount(UInt32), count, data*count, count, data*count, ...
        // MARK: 読み出しは、`metadataFile`が存在しなかった場合（学習が一切ない場合）に失敗する。
        // 無い以外の失敗を空とみなすと、続く書き出しで長期の学習が消える（本家と違う。ADR-054）
        let lt_metadata = Self::read_if_exists(&Self::metadata_file_url(false, directory_url))?
            .unwrap_or_else(|| vec![0, 0, 0, 0]);
        let mut metadata_offset = 0_usize;
        // 最初の4byteはentry countに対応する
        let entry_count = match lt_metadata.first_chunk::<4>() {
            Some(bytes) => u32::from_ne_bytes(*bytes),
            None => 0,
        };
        metadata_offset += 4;
        let entry_count = entry_count as usize;

        // 忘却対象の表層形（`Set<String>`: 正規等価で比べる）
        let forget_target_words: HashSet<String> = forget_targets
            .iter()
            .map(|element| nfc(&element.word).into_owned())
            .collect();
        let split = Self::TXT_FILE_SPLIT;
        // それぞれのloudstxt3ファイルに対して処理を行う
        'shards: for loudstxt_index in 0..entry_count.div_ceil(split) {
            let url = Self::loudstxt3_file_url(loudstxt_index, false, directory_url);
            let loudstxt_data = Self::read_if_exists(&url)?.unwrap_or_default();
            // Advance metadata even for a missing or malformed shard so subsequent
            // shards retain their correspondence with the metadata stream.
            let count = split.min(entry_count - loudstxt_index * split);
            let has_valid_header = Louds::loudstxt3_entry_count(&loudstxt_data) == Some(count);
            for i in 0..count {
                if metadata_offset >= lt_metadata.len() {
                    break 'shards;
                }
                // メタデータの読み取り
                // 1byteで項目数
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
                // バイナリ内部でのindex
                let elements = Louds::parse_loudstxt3_binary(
                    &loudstxt_data,
                    &[i64::try_from(i).unwrap_or(i64::MAX)],
                );
                // 該当部分を取り出してメタデータに従ってフィルター、trieに追加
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
                    // 忘却対象である場合は弾く（粗いチェック）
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
                    // 今日を表せないか、時計が記録より過去のときは、期限と半減を見ずに日付と回数を残す
                    // （本家は今日・回数 1 に置き換えるので、時計が直ると消える。ADR-059）
                    let today = today.filter(|&today| {
                        today >= metadata_element.last_updated_day
                            && today >= metadata_element.last_used_day
                    });
                    if let Some(today) = today {
                        if today - metadata_element.last_used_day >= 128 {
                            // 128日以上使っていない単語は除外
                            continue;
                        }
                        // 最後に使った日から 32 日を超えるたびに半減する。保存する日付は最後に使った日なので、
                        // 使うまでは次の保存でもまた半減する（本家と同じ）
                        while today - metadata_element.last_updated_day > 32 {
                            metadata_element.count >>= 1;
                            metadata_element.last_updated_day += 32;
                        }
                    }
                    let mut dicdata_element = dicdata_element;
                    // カウントがゼロになる場合除外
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
            // メモリ数上限を超過した場合、長いものから捨てる
            if i64::try_from(new_trie.dicdata.len()).unwrap_or(i64::MAX) > max_memory_count {
                break;
            }
        }
        // newTrieのデータからLOUDSを作り書き出す
        Self::update(&new_trie, directory_url)
    }

    /// 1 つの読みで保存する語。件数は 1 バイトなので、255 を超えたら最後に使った日が新しく
    /// 回数が多い順に選ぶ（同じなら先の語）。並びは元のまま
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

    /// ファイルを安全に書き出すため、以下の手順を取る
    ///
    /// 1. 各ファイルを`memory.louds.2`のように書き出す
    /// 2. `.pause`を書き出す
    /// 3. それぞれの`.2`を元ファイルの位置にコピーする
    /// 4. `.pause`を削除する
    ///
    /// 電源断に備え、2 の前に`.2`の中身を、4 の前にコピー先の中身をディスクへ確定させる。
    ///
    /// # Errors
    /// `.pause`があるとき（`PauseFileExist`）、またはファイルの書き出し・コピー・ディスクへの確定に失敗したとき
    /// （`.pause`が残れば`Interrupted`）。
    pub fn update(
        trie: &TemporalLearningMemoryTrie,
        directory_url: &Path,
    ) -> Result<(), LearningMemoryError> {
        // MARK: `.pause`の存在を確認し、存在していれば失敗させる
        if Self::file_exist(&Self::pause_file_url(directory_url)) {
            return Err(LearningMemoryError::PauseFileExist);
        }

        // MARK: 各ファイルを`.2`で書き出す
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
            // エントリ数をUInt32でマップ
            let mut result = to_u32(metadata.len()).to_ne_bytes().to_vec();
            for block in &metadata {
                result.extend(block.make_binary());
            }
            crate::file_system::write_data(&metadata_file_temp, &result)?;
        }

        let loudstxt3_file_count = {
            // Build sequential entries for loudstxt3
            let entries: Vec<(String, Vec<Row>)> = dicdata
                .into_iter()
                .map(|line| (line.ruby, line.data))
                .collect();
            Loudstxt3Builder::write_sequential_shards(&entries, Self::TXT_FILE_SPLIT, |index| {
                Self::loudstxt3_file_url(index, true, directory_url)
            })?
        };

        // MARK: `.pause`を作る前に、`.2`の中身をディスクへ確定させる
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

        // MARK: `.pause`ファイルを書き出す
        let pause = Self::pause_file_url(directory_url);
        crate::file_system::write_data(&pause, &[])
            // MARK: 各`.2`のファイルで元のファイルを上書きする
            .and_then(|()| {
                Self::overwrite_temp_files(
                    directory_url,
                    Some(&louds_file_temp),
                    Some(&louds_chars_file_temp),
                    Some(&metadata_file_temp),
                    Some(loudstxt3_file_count),
                    // MARK: 成功の場合、`.pause`ファイルも削除する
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

    /// 上書きが全て成功するまで、一時ファイルは削除してはいけない。安全のため、`.pause`を除きそもそも一時ファイルを一切削除しないようにする。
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
            // 復旧は 1 つずつ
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
        // 読み出し側で最初に読み出されるのは`.louds`なので、これを最後に書き出す方が安全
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

/// `TemporalLearningMemoryTrie.Node`
#[derive(Clone, Debug, Default)]
struct Node {
    /// loudstxt3の中のデータのインデックスリスト
    data_indices: Vec<usize>,
    /// characterのIDからインデックスへのマッピング。
    /// 元は `[UInt8: Int]`（列挙順は不定）。挿入順（最初に現れた順）にする。
    children: IndexMap<u8, usize>,
}

/// 一時記憶用のデータなので、複雑な形状にしない。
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

    /// 子をキーの昇順に並べたもの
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

    /// `chars` をたどってノードを返す。無ければ作る。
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

    /// 同じノードにあることがわかっているデータを一括で追加する場面で利用する関数
    /// 主にマージ時の利用を想定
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
                // すでにnodes[index]に同じデータが存在している場合、カウントを加算し、最後に使った日を後の方に変更する
                let current = at_mut(&mut self.metadata, data_index);
                current.last_used_day = current.last_used_day.max(metadata_element.last_used_day);
                current.last_updated_day = current
                    .last_updated_day
                    .max(metadata_element.last_updated_day);
                current.count += (u8::MAX - current.count).min(metadata_element.count);
                let updated = *current;
                let target = at_mut(&mut self.dicdata, data_index);
                *target = dicdata_element;
                // valueを更新する
                target.base_value = LongTermLearningMemory::value_for_data(&updated, target);
                target.metadata = DicdataElementMetadata::IS_LEARNED;
            } else {
                // まだnodes[index]に同じデータが存在していない場合、data末尾に新しい要素を追加してnodes[index]を更新する
                let data_index = self.dicdata.len();
                let mut dicdata_element = dicdata_element;
                dicdata_element.metadata = DicdataElementMetadata::IS_LEARNED;
                self.dicdata.push(dicdata_element);
                self.metadata.push(metadata_element);
                self.node_mut(index).data_indices.push(data_index);
            }
        }
    }

    /// ルビが同じだとわかっている場合に2つのDicdataElementが同じものか判定する関数
    fn same_dicdata_if_ruby_is_equal(left: &DicdataElement, right: &DicdataElement) -> bool {
        left.lcid == right.lcid && left.rcid == right.rcid && same_string(&left.word, &right.word)
    }

    /// `memorize(dicdataElement:chars:)`。`day` は元が `LearningManager.today` から読む「今日」。
    pub fn memorize(&mut self, dicdata_element: &DicdataElement, chars: &[u8], day: u16) {
        // Reject before creating nodes or metadata, including synthesized phrase entries.
        if !Loudstxt3Builder::is_valid_text(&dicdata_element.ruby, &dicdata_element.word) {
            return;
        }
        // 前の版でも読めるように、足した品詞は元の品詞に直して保存する（ADR-035）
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
            // adjustを更新する
            let target = at_mut(&mut self.dicdata, data_index);
            target.adjust = LongTermLearningMemory::value_for_data(&updated, dicdata_element)
                - dicdata_element.base_value;
            target.metadata = DicdataElementMetadata::IS_LEARNED;
        } else {
            let data_index = self.dicdata.len();
            let mut dicdata_element = dicdata_element.clone();
            let metadata_element = MetadataElement::new(day, 1);
            // adjustを更新する
            dicdata_element.adjust =
                LongTermLearningMemory::value_for_data(&metadata_element, &dicdata_element)
                    - dicdata_element.base_value;
            dicdata_element.metadata = DicdataElementMetadata::IS_LEARNED;
            self.dicdata.push(dicdata_element);
            self.metadata.push(metadata_element);
            self.node_mut(index).data_indices.push(data_index);
        }
    }

    /// `forget(dicdataElement:chars:)`: 存在しない（途中で道が切れる）ときは `false`。
    pub fn forget(&mut self, dicdata_element: &DicdataElement, chars: &[u8]) -> bool {
        let mut index = 0;
        for char in chars {
            if let Some(&next_index) = self.node(index).children.get(char) {
                index = next_index;
            } else {
                // 存在しない場合
                return false;
            }
        }
        // 存在する場合
        // 判定を緩めにする（表層形が一致すればすべて削除する）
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

    /// `movingTowardPrefixSearch(chars:depth:)`
    ///
    /// 戻り値の辞書（元は `[Int: [DicdataElement]]`）は、`depth` の小さい順（最初に現れた順）。
    /// `available_max_index` は元のまま「最後に子へ進む前のノードの番号」。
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

    /// `prefixMatch(chars:)`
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

    /// `prefixMatch(charOptions:maxCount:)`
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

/// `LearningConfig`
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

/// 「今日」を決めるための時計。1970-01-01 00:00:00 UTC からの秒数を返す（元の `Date().timeIntervalSince1970`）。
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

/// 実際の時刻を返す時計
#[must_use]
pub fn system_clock() -> Clock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |duration| duration.as_secs_f64())
    })
}

/// `final class LearningManager`
pub struct LearningManager {
    pub char2_u8: HashMap<Character, u8>,
    temporary_memory: TemporalLearningMemoryTrie,
    config: LearningConfig,
    memory_collapsed: bool,
    clock: Clock,
    /// 1 度の確定で、同じ語を 1 度だけ数えるか（ADR-040）。本家は、2 つの文節だけの文を文節の組と全体とで、
    /// 続けて確定した前の語を次の確定でも数える
    pub(super) counts_once: bool,
    /// 記憶を残したまま、変換で参照しないか（`ConvertRequestOptions::ignore_learning_memory`）
    pub(crate) ignored: bool,
    /// 読みごとの、覚えた語の点の上限を決める経路の点（ADR-053）。学習やユーザー辞書が変わったら捨てる
    pub(super) reading_values: HashMap<String, Option<(PValue, String)>>,
    /// `charID.chid` を読み取りの失敗で読めていないときの、辞書のフォルダー（あとで読み直す。ADR-062）
    pub(super) unread_char2_u8: Option<PathBuf>,
}

impl LearningManager {
    /// `charID.chid` を読み直す。読めたら置き換えて `true`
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

    /// `updateChar2Int8(bundleURL:target:)`: `louds/charID.chid` が読めなければ空のまま。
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

    /// `init(dictionaryURL:)`。時計は実際の時刻。
    #[must_use]
    pub fn new(dictionary_url: &Path) -> Self {
        Self::with_clock(dictionary_url, system_clock())
    }

    /// `init(dictionaryURL:)`（時計を指定する）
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

    /// `static var today`: `UInt16(Int(Date().timeIntervalSince1970) / 86400) - 19000`
    /// 時計が `u16` の範囲（2022-01-08 から 2149-06-06 まで）の外なら `None`（本家は停止する。ADR-060）
    #[must_use]
    pub fn today(&self) -> Option<u16> {
        let seconds = (self.clock)();
        if !seconds.is_finite() {
            return None;
        }
        // `as i64` は範囲外を端の値にするので、下の変換で `None` になる
        u16::try_from(seconds.trunc() as i64 / 86_400)
            .ok()?
            .checked_sub(19_000)
    }

    /// `keyToChars(_:char2UInt8:)`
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

    /// 変換で記憶を参照するか。
    fn uses_memory(&self) -> bool {
        !self.ignored && self.config.learning_type.need_using_memory()
    }

    /// `updateConfig(_:)`。元の戻り値（キャッシュを捨てるべきか）は常に `false`。
    pub fn update_config(&mut self, new_config: LearningConfig) -> bool {
        // 更新の必要がなければ何もしない
        if !new_config.learning_type.need_using_memory() {
            self.config = new_config;
            return false;
        }
        // ここで更新
        self.reading_values.clear();
        self.config = new_config.clone();

        // 学習の壊れ状態を確認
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

    /// `movingTowardPrefixSearchOnTemporaryMemory(charIDs:depth:)`（`depth` の既定は `0 ..< .max`）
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

    /// `update(data:)`
    pub fn update(&mut self, data: &[DicdataElement]) {
        self.update_with_part(&[], data);
    }

    /// `update(data:updatePart:)`: `update_part` のみを更新する。`data` の部分は更新しない。
    pub fn update_with_part(&mut self, data: &[DicdataElement], update_part: &[DicdataElement]) {
        if !self.config.learning_type.need_update_memory() {
            return;
        }
        self.reading_values.clear();
        // 日付を表せない時計では、何も覚えない（ADR-060）
        let Some(day) = self.today() else {
            return;
        };
        // 単語単位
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
        // 文節単位bigram
        let mut last_pair = None;
        {
            let mut first_clause: Option<DicdataElement> = None;
            let mut second_clause: Option<DicdataElement> = None;
            for (index, datum) in data.iter().chain(update_part).enumerate() {
                if let Some(mut new_first_clause) = first_clause.clone() {
                    if let Some(mut new_second_clause) = second_clause.clone() {
                        if DicdataStore::is_clause(new_first_clause.rcid, datum.lcid) {
                            // 更新対象のindexでなければcontinueする
                            if data.len() > index {
                                continue;
                            }
                            // firstClauseとsecondClauseがあって文節境界である場合, bigramを作って学習に入れる
                            let element = Self::joined(&new_first_clause, &new_second_clause);
                            // firstClauseを押し出す
                            first_clause = second_clause.take();
                            second_clause = Some(datum.clone());
                            let Some(chars) = Self::key_to_chars(&element.ruby, &self.char2_u8)
                            else {
                                continue;
                            };
                            self.temporary_memory.memorize(&element, &chars, day);
                        } else {
                            // firstClauseとsecondClauseがあって文節境界でない場合, secondClauseをアップデート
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
                        // firstClauseがあって文節境界である場合, secondClauseを作る
                        second_clause = Some(datum.clone());
                    } else {
                        // firstClauseがあって文節境界でない場合, firstClauseをアップデート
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
        // 全体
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
        // 文節の組として覚えたものと同じなら、1 度の確定を 2 度と数えない（ADR-040）
        if self.counts_once
            && last_pair.is_some_and(|pair| {
                // 覚えるときと同じく、足した品詞は元の品詞に直して比べる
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

    /// 2 つの文節をつないだ要素（lcid・rcid は前の文節、mid は後ろの文節）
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

    /// データに含まれる語彙の学習をリセットする関数
    ///
    /// # Errors
    /// 長期記憶を書き直せないとき（本家と違う挙動。ADR-042）。
    pub fn forget_memory(&mut self, data: &[DicdataElement]) -> Result<(), LearningMemoryError> {
        self.forget(data, false)
    }

    /// 読みも同じものだけを忘れる（本家に無い）。[`Self::forget_memory`] は、長期記憶では読みの違う同じ表記も忘れる。
    ///
    /// # Errors
    /// 長期記憶を書き直せないとき。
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
        // 1. temporary memoryを削除する
        for element in data {
            let Some(chars) = Self::key_to_chars(&element.ruby, &self.char2_u8) else {
                continue;
            };
            self.temporary_memory.forget(element, &chars);
        }
        let Some(memory_url) = self.config.memory_url.clone() else {
            return Ok(());
        };
        // 2. longterm memoryを削除する
        let result = LongTermLearningMemory::merge(
            self.temporary_memory.clone(),
            data,
            same_reading,
            &memory_url,
            self.config.max_memory_count,
            &self.char2_u8,
            || self.today(),
        );
        // マージが済んだので、temporaryMemoryを空にする。`.2`にそろった後の失敗も、残すと
        // 復旧の後に同じ分をもう一度足してしまうので空にする（ADR-054）
        if matches!(result, Ok(()) | Err(LearningMemoryError::Interrupted(_))) {
            self.temporary_memory = TemporalLearningMemoryTrie::new();
        }
        // 状態を更新する
        self.memory_collapsed = LongTermLearningMemory::memory_collapsed(&memory_url);
        result
    }

    /// `save()`: 保存を試みたら `Ok(true)`、保存するものが無ければ `Ok(false)`。
    ///
    /// # Errors
    /// 保存を試みて失敗したとき（本家と違う挙動。ADR-042）。
    pub fn save(&mut self) -> Result<bool, LearningMemoryError> {
        let Some(memory_url) = self
            .config
            .memory_url
            .clone()
            .filter(|_| self.config.learning_type.need_update_memory())
        else {
            return Ok(false);
        };
        // 前の保存が途中で終わっていれば、新しい学習が無くても復旧する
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
        // マージが済んだので、temporaryMemoryを空にする。`.2`にそろった後の失敗も、残すと
        // 復旧の後に同じ分をもう一度足してしまうので空にする（ADR-054）
        if matches!(result, Ok(()) | Err(LearningMemoryError::Interrupted(_))) {
            self.temporary_memory = TemporalLearningMemoryTrie::new();
        }
        // 状態を更新する
        self.memory_collapsed = LongTermLearningMemory::memory_collapsed(&memory_url);
        result.map(|()| true)
    }

    /// 長期記憶の、使わなくなったシャードのファイルを消す（[`LongTermLearningMemory::remove_stale_shards`]）。
    /// 学習を書かない設定のときは何もしない。消したファイルがあれば true を返す。
    ///
    /// # Errors
    /// フォルダーを読めないとき、またはファイルを消せないとき。
    pub fn remove_stale_files(&self) -> io::Result<bool> {
        match self.config.memory_url.as_deref() {
            Some(memory_url) if self.config.learning_type.need_update_memory() => {
                LongTermLearningMemory::remove_stale_shards(memory_url)
            }
            _ => Ok(false),
        }
    }

    /// `resetMemory()`
    ///
    /// # Errors
    /// 長期記憶のファイルを消せないとき（本家と違う挙動。ADR-042）。
    pub fn reset_memory(&mut self) -> io::Result<()> {
        self.temporary_memory = TemporalLearningMemoryTrie::new();
        self.reading_values.clear();
        let Some(memory_url) = self.config.memory_url.as_deref() else {
            return Ok(());
        };
        let result = LongTermLearningMemory::reset(memory_url);
        // 状態を更新する
        self.memory_collapsed = LongTermLearningMemory::memory_collapsed(memory_url);
        result
    }
}
