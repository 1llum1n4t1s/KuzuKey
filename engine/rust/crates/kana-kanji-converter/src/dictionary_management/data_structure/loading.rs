//! `DataStructure/extension LOUDS.swift`: LOUDS・loudstxt3 の読み込み。
//!
//! ファイルの解釈は元と同じバイト列の読み方にする（LOUDS 本体は `Data.toArray(of: UInt64.self)` のあと
//! `.littleEndian`、loudstxt3 は 1 バイトずつ組み立てるリトルエンディアン）。

use std::fs;
use std::path::Path;

use swift_utils::data_utils::to_array;
use swift_utils::debug;

use super::louds::Louds;
use super::trap::{at, sub, to_index};
use crate::PValue;
use crate::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};

/// `readUInt16LE`
fn read_u16_le(data: &[u8], offset: usize) -> u16 {
    let b0 = u16::from(at(data, offset));
    let b1 = u16::from(at(data, offset + 1));
    b0 | (b1 << 8)
}

/// `readUInt32LE`
fn read_u32_le(data: &[u8], offset: usize) -> u32 {
    let b0 = u32::from(at(data, offset));
    let b1 = u32::from(at(data, offset + 1));
    let b2 = u32::from(at(data, offset + 2));
    let b3 = u32::from(at(data, offset + 3));
    b0 | (b1 << 8) | (b2 << 16) | (b3 << 24)
}

impl Louds {
    /// `loadLOUDSBinary(from:)`
    fn load_louds_binary(path: &Path) -> Option<Vec<u64>> {
        match fs::read(path) {
            Ok(data) => Some(to_array::<u64>(&data)),
            Err(error) => {
                debug!(error);
                None
            }
        }
    }

    /// LOUDS をファイルから読み込む。
    ///
    /// - `identifier`: ファイル名。
    /// - 戻り値: 存在すれば LOUDS データを返し、存在しなければ `None` を返す。
    #[must_use]
    pub fn load(identifier: &str, dictionary_url: &Path) -> Option<Self> {
        let chars_url = dictionary_url.join(format!("louds/{identifier}.loudschars2"));
        let louds_url = dictionary_url.join(format!("louds/{identifier}.louds"));
        Self::load_files(&chars_url, &louds_url)
    }

    /// `loadMemory(memoryURL:)`
    #[must_use]
    pub fn load_memory(memory_url: &Path) -> Option<Self> {
        Self::load_files(
            &memory_url.join("memory.loudschars2"),
            &memory_url.join("memory.louds"),
        )
    }

    /// `loadUserDictionary(userDictionaryURL:)`
    #[must_use]
    pub fn load_user_dictionary(user_dictionary_url: &Path) -> Option<Self> {
        Self::load_files(
            &user_dictionary_url.join("user.loudschars2"),
            &user_dictionary_url.join("user.louds"),
        )
    }

    /// `loadUserShortcuts(userDictionaryURL:)`
    #[must_use]
    pub fn load_user_shortcuts(user_dictionary_url: &Path) -> Option<Self> {
        Self::load_files(
            &user_dictionary_url.join("user_shortcuts.loudschars2"),
            &user_dictionary_url.join("user_shortcuts.louds"),
        )
    }

    /// `load(charsURL:loudsURL:)`
    fn load_files(chars_url: &Path, louds_url: &Path) -> Option<Self> {
        let node_index2id = match fs::read(chars_url) {
            Ok(data) => data,
            Err(error) => {
                debug!(format!(
                    "Error: {}に対するLOUDSファイルが存在しません。このエラーは無視できる可能性があります。 Description: {error}",
                    louds_url.display()
                ));
                return None;
            }
        };
        let bytes = Self::load_louds_binary(louds_url)?;
        // `.littleEndian`: ネイティブで読んだ値をリトルエンディアンの解釈にそろえる。
        Some(Self::new(
            bytes.into_iter().map(u64::to_le).collect(),
            &node_index2id,
        ))
    }

    /// 1 つの ruby に当たる loudstxt3 のエントリを読む。
    ///
    /// 数値の行と文字列の欄が合わなければ、その ruby のグループ全体を捨てて空を返す。
    #[must_use]
    pub fn parse_binary(binary: &[u8]) -> Vec<DicdataElement> {
        if binary.len() < 2 {
            return Vec::new();
        }
        let count = usize::from(read_u16_le(binary, 0));
        // 各行は UInt16 の ID が 3 つと Float32 のスコア 1 つ。
        if count == 0 || count > (binary.len() - 2) / 10 {
            return Vec::new();
        }
        let text_start = 2 + count * 10;

        let mut field_start = text_start;
        let mut ruby: Option<String> = None;
        let mut dicdata: Vec<DicdataElement> = Vec::with_capacity(count);
        // 末尾の空の word を残すため、終端の位置まで含める。
        for offset in text_start..=binary.len() {
            if offset == binary.len() || at(binary, offset) == b'\t' {
                let field_bytes = sub(binary, field_start..offset);
                // 不正な UTF-8 は修復されて元のバイト列と一致しなくなる。Rust では検証で同じ判定になる。
                let Ok(field) = std::str::from_utf8(field_bytes) else {
                    return Vec::new();
                };
                if let Some(ruby) = &ruby {
                    if dicdata.len() >= count {
                        return Vec::new();
                    }
                    let row_offset = 2 + dicdata.len() * 10;
                    let word = if field.is_empty() {
                        ruby.as_str()
                    } else {
                        field
                    };
                    dicdata.push(DicdataElement::new(
                        word,
                        ruby.as_str(),
                        i64::from(read_u16_le(binary, row_offset)),
                        i64::from(read_u16_le(binary, row_offset + 2)),
                        i64::from(read_u16_le(binary, row_offset + 4)),
                        PValue::from_bits(read_u32_le(binary, row_offset + 6)),
                        0.0,
                        DicdataElementMetadata::EMPTY,
                    ));
                } else {
                    if field.is_empty() {
                        return Vec::new();
                    }
                    ruby = Some(field.to_owned());
                }
                field_start = offset + 1;
            }
        }
        if dicdata.len() == count {
            dicdata
        } else {
            Vec::new()
        }
    }

    /// `getUserDictionaryDataForLoudstxt3`
    #[must_use]
    pub fn get_user_dictionary_data_for_loudstxt3(
        identifier: &str,
        indices: &[i64],
        cache: Option<&[u8]>,
        user_dictionary_url: &Path,
    ) -> Vec<DicdataElement> {
        Self::get_data_from(
            cache,
            &user_dictionary_url.join(format!("{identifier}.loudstxt3")),
            indices,
            "get_user_dictionary_data_for_loudstxt3",
        )
    }

    /// `getUserShortcutsDataForLoudstxt3`
    #[must_use]
    pub fn get_user_shortcuts_data_for_loudstxt3(
        identifier: &str,
        indices: &[i64],
        cache: Option<&[u8]>,
        user_dictionary_url: &Path,
    ) -> Vec<DicdataElement> {
        Self::get_data_from(
            cache,
            &user_dictionary_url.join(format!("{identifier}.loudstxt3")),
            indices,
            "get_user_shortcuts_data_for_loudstxt3",
        )
    }

    /// `getMemoryDataForLoudstxt3`
    #[must_use]
    pub fn get_memory_data_for_loudstxt3(
        identifier: &str,
        indices: &[i64],
        cache: Option<&[u8]>,
        memory_url: &Path,
    ) -> Vec<DicdataElement> {
        Self::get_data_from(
            cache,
            &memory_url.join(format!("{identifier}.loudstxt3")),
            indices,
            "get_memory_data_for_loudstxt3",
        )
    }

    /// `getDataForLoudstxt3`
    #[must_use]
    pub fn get_data_for_loudstxt3(
        identifier: &str,
        indices: &[i64],
        cache: Option<&[u8]>,
        dictionary_url: &Path,
    ) -> Vec<DicdataElement> {
        Self::get_data_from(
            cache,
            &dictionary_url.join(format!("louds/{identifier}.loudstxt3")),
            indices,
            "get_data_for_loudstxt3",
        )
    }

    /// 4 つの `get...DataForLoudstxt3` の共通部分: キャッシュがあればそれを、なければファイルを読む。
    fn get_data_from(
        cache: Option<&[u8]>,
        path: &Path,
        indices: &[i64],
        function: &str,
    ) -> Vec<DicdataElement> {
        if let Some(cache) = cache {
            return Self::parse_loudstxt3_binary(cache, indices);
        }
        match fs::read(path) {
            Ok(data) => Self::parse_loudstxt3_binary(&data, indices),
            Err(error) => {
                debug!(function, error);
                Vec::new()
            }
        }
    }

    /// offset table 全体を検証して、エントリ数を返す。
    #[must_use]
    pub fn loudstxt3_entry_count(binary: &[u8]) -> Option<usize> {
        if binary.len() < 2 {
            return None;
        }
        let count = usize::from(read_u16_le(binary, 0));
        if count > (binary.len() - 2) / 4 {
            return None;
        }
        Some(count)
    }

    /// `parseLoudstxt3Binary(binary:indices:)`
    #[must_use]
    pub fn parse_loudstxt3_binary(binary: &[u8], indices: &[i64]) -> Vec<DicdataElement> {
        let Some(count) = Self::loudstxt3_entry_count(binary) else {
            return Vec::new();
        };
        let header_size = 2 + count * 4;
        let mut out: Vec<DicdataElement> = Vec::with_capacity(indices.len().saturating_mul(2));
        for &idx in indices {
            if idx < 0 || idx >= count as i64 {
                continue;
            }
            let idx = to_index(idx);
            let start = read_u32_le(binary, 2 + idx * 4) as usize;
            let end = if idx == count - 1 {
                binary.len()
            } else {
                read_u32_le(binary, 2 + (idx + 1) * 4) as usize
            };
            if start < header_size || start >= end || end > binary.len() {
                continue;
            }
            out.extend(Self::parse_binary(sub(binary, start..end)));
        }
        out
    }
}
