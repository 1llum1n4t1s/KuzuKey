use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use super::entry::{CIDData, DicdataElement, DicdataElementMetadata};
use crate::PValue;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Content(u32),
    Function(u32),
    Break,
}

fn hash(text: &str, seed: u32) -> u32 {
    let mut hash = 2_166_136_261 ^ seed;
    for byte in text.bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(16_777_619);
    }
    hash.max(1)
}

#[must_use]
pub fn key(word: &str) -> u32 {
    let is_kana = |c: char| ('ぁ'..='ゖ').contains(&c);
    let stem = word.trim_end_matches(is_kana);
    hash(if stem.is_empty() { word } else { stem }, 0)
}

#[must_use]
pub fn role(word: &str, lcid: i64) -> Role {
    if word.is_empty() {
        return Role::Break;
    }
    match CIDData::base(lcid) {
        11..=52 | 561..=867 | 1281..=1285 | 1287..=1294 | 1314 => Role::Content(key(word)),
        53..=554 | 868..=1280 | 1297..=1305 | 1308..=1313 => {
            Role::Function(hash(word, lcid as u32))
        }
        _ => Role::Break,
    }
}

#[must_use]
pub fn homophone_key(word: u32, ruby: &str) -> u32 {
    hash(ruby, word)
}

#[must_use]
pub fn homophone(data: &DicdataElement) -> u32 {
    let is_kanji = |c: char| c == '々' || ('\u{4e00}'..='\u{9fff}').contains(&c);
    let is_noun = matches!(CIDData::base(data.lcid), 1281..=1285 | 1287..=1294);
    let is_chosen = data.metadata.contains(DicdataElementMetadata::IS_LEARNED)
        || data
            .metadata
            .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY);
    if is_noun && !is_chosen && data.word.contains(is_kanji) {
        homophone_key(key(&data.word), &data.ruby)
    } else {
        0
    }
}

const FAR_WORDS: usize = 7;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LeftWords {
    near: u32,
    far: [u32; FAR_WORDS],
}

impl LeftWords {
    pub const EMPTY: Self = Self {
        near: 0,
        far: [0; FAR_WORDS],
    };

    #[must_use]
    pub fn followed_by(self, role: Role) -> Self {
        let near = match role {
            Role::Content(key) => key,
            Role::Function(_) => return self,
            Role::Break => 0,
        };
        let mut far = self.far;
        if self.near != 0 && self.near != near {
            far.rotate_right(1);
            if let Some(first) = far.first_mut() {
                *first = self.near;
            }
        }
        Self { near, far }
    }
}

fn pair_hash(left: u32, right: u32) -> u64 {
    let mut x = (u64::from(left) << 32) | u64::from(right);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[derive(Debug, Default)]
pub struct ScoreTable {
    slots: Vec<u32>,
    lowest: f32,
    highest: f32,
}

impl ScoreTable {
    const UNIT: f32 = 0.06;
    const ZERO: f32 = 100.0;

    fn read(reader: &mut impl Read, length: usize) -> io::Result<Self> {
        let mut slots = Vec::with_capacity(length);
        let mut buffer = vec![0u8; 64 * 1024];
        while slots.len() < length {
            let size = (length - slots.len()).saturating_mul(4).min(buffer.len());
            let chunk = buffer.get_mut(..size).ok_or_else(broken)?;
            read_exact(reader, chunk)?;
            slots.extend(
                chunk
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .copied()
                    .map(u32::from_le_bytes),
            );
        }
        slots
            .contains(&0)
            .then(|| Self::new(slots))
            .ok_or_else(broken)
    }

    #[must_use]
    pub fn build(pairs: &[(u32, u32, f32)]) -> Self {
        let size = pairs.len() * 4 / 3 + 1;
        let mut slots = vec![0u32; size];
        for &(left, right, score) in pairs {
            let (mut at, tag) = Self::place(left, right, size);
            while slots.get(at).is_some_and(|slot| *slot != 0) {
                at = (at + 1) % size;
            }
            if let Some(slot) = slots.get_mut(at) {
                *slot = tag | ((score / Self::UNIT + Self::ZERO).round().clamp(1.0, 255.0) as u32);
            }
        }
        Self::new(slots)
    }

    fn new(slots: Vec<u32>) -> Self {
        let (lowest, highest) = slots
            .iter()
            .filter(|slot| **slot != 0)
            .fold((u32::MAX, 0), |(lowest, highest), slot| {
                (lowest.min(slot & 0xff), highest.max(slot & 0xff))
            });
        let (lowest, highest) = if highest == 0 {
            (0.0, 0.0)
        } else {
            (Self::score(lowest), Self::score(highest))
        };
        Self {
            slots,
            lowest,
            highest,
        }
    }

    fn score(slot: u32) -> f32 {
        ((slot & 0xff) as f32 - Self::ZERO) * Self::UNIT
    }

    fn highest(&self, weight: PValue) -> PValue {
        (self.highest * weight).max(self.lowest * weight).max(0.0)
    }

    fn place(left: u32, right: u32, size: usize) -> (usize, u32) {
        let hash = pair_hash(left, right);
        (
            ((hash >> 24) % size as u64) as usize,
            ((hash & 0xff_ffff) as u32) << 8,
        )
    }

    #[must_use]
    pub fn get(&self, left: u32, right: u32) -> f32 {
        if self.slots.is_empty() {
            return 0.0;
        }
        let (mut at, tag) = Self::place(left, right, self.slots.len());
        while let Some(&slot) = self.slots.get(at) {
            if slot == 0 {
                break;
            }
            if slot & 0xffff_ff00 == tag {
                return Self::score(slot);
            }
            at = (at + 1) % self.slots.len();
        }
        0.0
    }
}

const MAGIC: &[u8; 8] = b"KZAFF\0\0\x03";

#[must_use]
pub fn tables_to_bytes(tables: &[ScoreTable]) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    for table in tables {
        bytes.extend((table.slots.len() as u32).to_le_bytes());
        bytes.extend(table.slots.iter().flat_map(|slot| slot.to_le_bytes()));
    }
    bytes
}

#[must_use]
pub fn tables_from_bytes<const N: usize>(bytes: &[u8]) -> Option<[ScoreTable; N]> {
    read_tables(bytes, bytes.len() as u64).ok()
}

fn broken() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidData)
}

fn read_exact(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<()> {
    reader.read_exact(buffer).map_err(|error| {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            broken()
        } else {
            error
        }
    })
}

fn read_tables<const N: usize>(
    mut reader: impl Read,
    remaining: u64,
) -> io::Result<[ScoreTable; N]> {
    let mut magic = [0; MAGIC.len()];
    let mut remaining = remaining
        .checked_sub(magic.len() as u64)
        .ok_or_else(broken)?;
    read_exact(&mut reader, &mut magic)?;
    if &magic != MAGIC {
        return Err(broken());
    }
    let mut tables = Vec::with_capacity(N);
    for _ in 0..N {
        let mut length = [0; 4];
        remaining = remaining.checked_sub(4).ok_or_else(broken)?;
        read_exact(&mut reader, &mut length)?;
        let length = u32::from_le_bytes(length);
        remaining = remaining
            .checked_sub(u64::from(length) * 4)
            .ok_or_else(broken)?;
        tables.push(ScoreTable::read(&mut reader, length as usize)?);
    }
    if remaining != 0 {
        return Err(broken());
    }
    tables.try_into().map_err(|_| broken())
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Weights {
    pub content: PValue,
    pub content_cap: PValue,
    pub neighbor: PValue,
    pub far: PValue,
    pub far_cap: PValue,
}

#[derive(Debug, Default)]
pub struct Affinity {
    content: ScoreTable,
    neighbor: ScoreTable,
    far: ScoreTable,
    weights: Weights,
}

impl Affinity {
    #[must_use]
    pub fn load(path: &Path, weights: Weights) -> Option<Self> {
        Self::load_with(true, path, weights)
    }

    pub(super) fn load_with(wait: bool, path: &Path, weights: Weights) -> Option<Self> {
        let [content, neighbor, far] = crate::file_system::retry_read(wait, || {
            let file = File::open(path)?;
            let length = file.metadata()?.len();
            read_tables(file, length)
        })
        .ok()?;
        Some(Self {
            content,
            neighbor,
            far,
            weights,
        })
    }

    #[must_use]
    pub(super) fn highest_bonus(&self, next: Role) -> PValue {
        match next {
            Role::Content(_) => self
                .content
                .highest(self.weights.content)
                .min(self.weights.content_cap)
                .max(0.0),
            _ => 0.0,
        }
    }

    #[must_use]
    pub(super) fn highest_neighbor(&self, left: Role, right: Role) -> PValue {
        match (left, right) {
            (Role::Content(_), Role::Function(_)) | (Role::Function(_), Role::Content(_)) => {
                self.neighbor.highest(self.weights.neighbor)
            }
            _ => 0.0,
        }
    }

    #[must_use]
    pub fn bonus(&self, left: &LeftWords, next: Role) -> PValue {
        match next {
            Role::Content(right) if left.near != 0 => (self.content.get(left.near, right)
                * self.weights.content)
                .min(self.weights.content_cap),
            _ => 0.0,
        }
    }

    #[must_use]
    pub fn far(&self, left: &LeftWords, next: u32) -> PValue {
        if next == 0 {
            return 0.0;
        }
        let words = left.far.iter().enumerate().filter(|(index, word)| {
            **word != 0 && !left.far.iter().take(*index).any(|other| other == *word)
        });
        let score: f32 = words.map(|(_, word)| self.far.get(*word, next)).sum();
        (score * self.weights.far)
            .max(-self.weights.far_cap)
            .min(0.0)
    }

    #[must_use]
    pub fn neighbor(&self, left: Role, right: Role) -> PValue {
        match (left, right) {
            (Role::Content(left), Role::Function(right))
            | (Role::Function(left), Role::Content(right)) => {
                self.neighbor.get(left, right) * self.weights.neighbor
            }
            _ => 0.0,
        }
    }
}

#[must_use]
pub fn carry(previous: LeftWords, data: &DicdataElement) -> LeftWords {
    previous.followed_by(role(&data.word, data.lcid))
}
