use std::io;
use std::path::Path;

use swift_utils::data_utils::to_array;
use swift_utils::debug;

use super::louds::Louds;
use super::trap::{at, sub, to_index};
use crate::PValue;
use crate::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};

fn read_u16_le(data: &[u8], offset: usize) -> u16 {
    let b0 = u16::from(at(data, offset));
    let b1 = u16::from(at(data, offset + 1));
    b0 | (b1 << 8)
}

fn read_u32_le(data: &[u8], offset: usize) -> u32 {
    let b0 = u32::from(at(data, offset));
    let b1 = u32::from(at(data, offset + 1));
    let b2 = u32::from(at(data, offset + 2));
    let b3 = u32::from(at(data, offset + 3));
    b0 | (b1 << 8) | (b2 << 16) | (b3 << 24)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoudsFiles {
    Valid,
    Missing,
    Invalid,
}

fn is_tree(bits: &[u64], nodes: usize) -> bool {
    if nodes < 2
        || bits.len() != (2 * nodes - 1).div_ceil(64)
        || bits.first().map(|w| w >> 62) != Some(2)
    {
        return false;
    }
    let (mut ones, mut zeros) = (0_usize, 0_usize);
    for &word in bits {
        let word_ones = word.count_ones() as usize;
        let word_zeros = 64 - word_ones;
        if ones >= zeros + 64 && zeros + word_zeros < nodes {
            ones += word_ones;
            zeros += word_zeros;
            continue;
        }
        for bit in (0..64).rev() {
            if word >> bit & 1 == 1 {
                ones += 1;
            } else {
                zeros += 1;
                let fits = if zeros < nodes {
                    ones >= zeros
                } else {
                    zeros == nodes && ones == nodes - 1
                };
                if !fits {
                    return false;
                }
            }
        }
    }
    zeros == nodes
}

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tree_tests;

impl Louds {
    #[must_use]
    pub fn load(identifier: &str, dictionary_url: &Path) -> Option<Self> {
        Self::try_load(identifier, dictionary_url).ok().flatten()
    }

    #[must_use]
    pub fn load_memory(memory_url: &Path) -> Option<Self> {
        Self::try_load_user(memory_url, "memory").ok().flatten()
    }

    #[must_use]
    pub fn load_user_dictionary(user_dictionary_url: &Path) -> Option<Self> {
        Self::try_load_user(user_dictionary_url, "user")
            .ok()
            .flatten()
    }

    #[must_use]
    pub fn load_user_shortcuts(user_dictionary_url: &Path) -> Option<Self> {
        Self::try_load_user(user_dictionary_url, "user_shortcuts")
            .ok()
            .flatten()
    }

    pub(crate) fn try_load(identifier: &str, dictionary_url: &Path) -> io::Result<Option<Self>> {
        Self::try_load_user(&dictionary_url.join("louds"), identifier)
    }

    pub(crate) fn try_load_user(directory: &Path, base_name: &str) -> io::Result<Option<Self>> {
        Ok(match Self::read_checked_files(directory, base_name)? {
            (LoudsFiles::Valid, louds) => louds,
            _ => None,
        })
    }

    pub fn check_user_files(directory: &Path, base_name: &str) -> io::Result<LoudsFiles> {
        Ok(Self::read_checked_files(directory, base_name)?.0)
    }

    fn read_checked_files(
        directory: &Path,
        base_name: &str,
    ) -> io::Result<(LoudsFiles, Option<Self>)> {
        let Some((bits, node_index2id)) = Self::read_files(directory, base_name)? else {
            return Ok((LoudsFiles::Missing, None));
        };
        if !is_tree(&bits, node_index2id.len()) {
            return Ok((LoudsFiles::Invalid, None));
        }
        Ok((LoudsFiles::Valid, Some(Self::new(bits, &node_index2id))))
    }

    fn read_files(directory: &Path, name: &str) -> io::Result<Option<(Vec<u64>, Vec<u8>)>> {
        let read = |extension: &str| {
            let path = directory.join(format!("{name}.{extension}"));
            match crate::file_system::read(&path) {
                Ok(data) => Ok(Some(data)),
                Err(error) => {
                    debug!(format!(
                        "Error: {}を読めません。無いだけなら無視できる可能性があります。 Description: {error}",
                        path.display()
                    ));
                    if error.kind() == io::ErrorKind::NotFound {
                        Ok(None)
                    } else {
                        Err(error)
                    }
                }
            }
        };
        let Some(node_index2id) = read("loudschars2")? else {
            return Ok(None);
        };
        let Some(data) = read("louds")? else {
            return Ok(None);
        };
        let bits = to_array::<u64>(&data).into_iter().map(u64::to_le).collect();
        Ok(Some((bits, node_index2id)))
    }

    #[must_use]
    pub fn parse_binary(binary: &[u8]) -> Vec<DicdataElement> {
        if binary.len() < 2 {
            return Vec::new();
        }
        let count = usize::from(read_u16_le(binary, 0));
        if count == 0 || count > (binary.len() - 2) / 10 {
            return Vec::new();
        }
        let text_start = 2 + count * 10;

        let mut field_start = text_start;
        let mut ruby: Option<&str> = None;
        let mut dicdata: Vec<DicdataElement> = Vec::with_capacity(count);
        for offset in text_start..=binary.len() {
            if offset == binary.len() || at(binary, offset) == b'\t' {
                let field_bytes = sub(binary, field_start..offset);
                let Ok(field) = std::str::from_utf8(field_bytes) else {
                    return Vec::new();
                };
                if let Some(ruby) = ruby {
                    if dicdata.len() >= count {
                        return Vec::new();
                    }
                    let row_offset = 2 + dicdata.len() * 10;
                    let word = if field.is_empty() { ruby } else { field };
                    dicdata.push(DicdataElement::new(
                        word,
                        ruby,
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
                    ruby = Some(field);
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

    fn get_data_from(
        cache: Option<&[u8]>,
        path: &Path,
        indices: &[i64],
        function: &str,
    ) -> Vec<DicdataElement> {
        if let Some(cache) = cache {
            return Self::parse_loudstxt3_binary(cache, indices);
        }
        match crate::file_system::read(path) {
            Ok(data) => Self::parse_loudstxt3_binary(&data, indices),
            Err(error) => {
                debug!(function, error);
                Vec::new()
            }
        }
    }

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
