//! 単語どうしの相性（本家に無い。ADR-036・ADR-037・ADR-039）
//!
//! 文章から数えた 3 つの表を持つ。
//! - 内容語（名詞・動詞・形容詞・副詞）の組が、偶然より多く続く度合い。間に助詞や助動詞があってもなくても
//!   同じ組として数えるので、「傘が無くなった」の文章から「かさなくなった」の変換に点を足せる。
//! - すぐ隣り合う内容語と助詞・助動詞などの組が、品詞のつながりから見込まれるより多いか少ないか。
//! - 同じ文の離れた内容語から見て、同じ読みのほかの名詞より合わない度合い。「保健師の指導を交えた」の後の
//!   「けんしん」で、「検診」より「健診」を選べる。

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use super::entry::{CIDData, DicdataElement, DicdataElementMetadata};
use crate::PValue;

/// 続く語から見た、単語の役割
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// 内容語。中の値は語幹の鍵
    Content(u32),
    /// 助詞・助動詞・接尾など。左の内容語をそのまま次へ渡す。中の値は表記と品詞の鍵
    Function(u32),
    /// 記号・数・接続詞など。左の内容語を忘れる
    Break,
}

fn hash(text: &str, seed: u32) -> u32 {
    let mut hash = 2_166_136_261 ^ seed;
    for byte in text.bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(16_777_619);
    }
    hash.max(1)
}

/// 語幹から鍵を作る。活用で変わる送り仮名を落とし、「無くなっ」と「無い」を同じ語として扱う
#[must_use]
pub fn key(word: &str) -> u32 {
    let is_kana = |c: char| ('ぁ'..='ゖ').contains(&c);
    let stem = word.trim_end_matches(is_kana);
    hash(if stem.is_empty() { word } else { stem }, 0)
}

/// 単語の役割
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

/// 離れた内容語との相性を見る名詞の鍵。同じ表記でも、読みごとに比べる相手が違うので、語の鍵に読みを混ぜる
#[must_use]
pub fn homophone_key(word: u32, ruby: &str) -> u32 {
    hash(ruby, word)
}

/// 単語の、離れた内容語との相性を見るための鍵。漢字のある名詞だけにあり、ほかは 0。
/// 学習した語と利用者が登録した語は、本人が選んだものなので下げない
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

/// 直近の内容語のほかに、相性を見る内容語の数
const FAR_WORDS: usize = 7;

/// 次の単語から見た、左にある内容語の鍵（無いところは 0）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LeftWords {
    /// 直近の内容語。記号などをまたぐと忘れる
    near: u32,
    /// それより前の内容語。近い順で、記号などをまたいでも忘れない
    far: [u32; FAR_WORDS],
}

impl LeftWords {
    /// 左に何も無い
    pub const EMPTY: Self = Self {
        near: 0,
        far: [0; FAR_WORDS],
    };

    /// 後ろに単語が続いたときの、左の内容語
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

/// 2 つの鍵の組から得点を引く表。1 組を 4 バイト（照合用のハッシュ 24 ビットと得点 8 ビット）で持つ
#[derive(Debug, Default)]
pub struct ScoreTable {
    slots: Vec<u32>,
}

impl ScoreTable {
    /// 得点 1 つぶんの大きさ
    const UNIT: f32 = 0.06;
    /// 得点 0 を表す値。これより小さければ減点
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
        // 空きが無い表は、表に無い組を引いたときに探し終わらない
        slots
            .contains(&0)
            .then_some(Self { slots })
            .ok_or_else(broken)
    }

    /// 組の得点の一覧から表を作る。得点は -5.9〜9.3 に収める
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
        Self { slots }
    }

    fn place(left: u32, right: u32, size: usize) -> (usize, u32) {
        let hash = pair_hash(left, right);
        (
            ((hash >> 24) % size as u64) as usize,
            ((hash & 0xff_ffff) as u32) << 8,
        )
    }

    /// 組の得点。表に無い組は 0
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
                return ((slot & 0xff) as f32 - Self::ZERO) * Self::UNIT;
            }
            at = (at + 1) % self.slots.len();
        }
        0.0
    }
}

/// 表のファイルの先頭。形式を変えたら最後の数字を変える
const MAGIC: &[u8; 8] = b"KZAFF\0\0\x03";

/// 表を 1 つのファイルの中身にまとめる
#[must_use]
pub fn tables_to_bytes(tables: &[ScoreTable]) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    for table in tables {
        bytes.extend((table.slots.len() as u32).to_le_bytes());
        bytes.extend(table.slots.iter().flat_map(|slot| slot.to_le_bytes()));
    }
    bytes
}

/// [`tables_to_bytes`] の逆。形式や表の数が違うか壊れていれば `None`
#[must_use]
pub fn tables_from_bytes<const N: usize>(bytes: &[u8]) -> Option<[ScoreTable; N]> {
    read_tables(bytes, bytes.len() as u64).ok()
}

/// 形式違い・長さ不足。読み直しても変わらない（`InvalidData`）
fn broken() -> io::Error {
    io::Error::from(io::ErrorKind::InvalidData)
}

/// 途中で終わるのは長さ不足。ほかの読み取りの失敗はそのまま返す
fn read_exact(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<()> {
    reader.read_exact(buffer).map_err(|error| {
        if error.kind() == io::ErrorKind::UnexpectedEof {
            broken()
        } else {
            error
        }
    })
}

/// `remaining` バイトの表を読む。ファイル全体を一度に持たず、少しずつ表へ読み込む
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
        // 確保する前に、残りに収まるかを見る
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

/// 得点を点数にするときの強さ
#[derive(Clone, Copy, Debug, Default)]
pub struct Weights {
    /// 内容語の組の得点に掛ける値
    pub content: PValue,
    /// 内容語の組 1 つに足す点数の上限
    pub content_cap: PValue,
    /// 隣り合う組の得点に掛ける値
    pub neighbor: PValue,
    /// 離れた内容語との得点に掛ける値
    pub far: PValue,
    /// 離れた内容語のために引く点数の上限
    pub far_cap: PValue,
}

/// 単語どうしの相性
#[derive(Debug, Default)]
pub struct Affinity {
    content: ScoreTable,
    neighbor: ScoreTable,
    far: ScoreTable,
    weights: Weights,
}

impl Affinity {
    /// 表を読む。形式が違うか壊れていれば `None`
    #[must_use]
    pub fn load(path: &Path, weights: Weights) -> Option<Self> {
        Self::load_with(true, path, weights)
    }

    /// [`Self::load`] の、開けないときに待って開き直すか（`wait`）を選ぶ版
    pub(super) fn load_with(wait: bool, path: &Path, weights: Weights) -> Option<Self> {
        // 開いてから読み終えるまでの失敗を数えて、読み直せるようにする（範囲ロックは読むときに失敗する）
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

    /// 左の内容語の後ろに `next` が続くときに足す点数。表に無い組は 0
    #[must_use]
    pub fn bonus(&self, left: &LeftWords, next: Role) -> PValue {
        match next {
            Role::Content(right) if left.near != 0 => (self.content.get(left.near, right)
                * self.weights.content)
                .min(self.weights.content_cap),
            _ => 0.0,
        }
    }

    /// 離れた内容語から見て、`next`（[`homophone`] の値）より合う同じ読みの名詞があるときの減点。
    /// 合う語の得点は、ほかの語からの減点を打ち消すだけで、点数は足さない
    #[must_use]
    pub fn far(&self, left: &LeftWords, next: u32) -> PValue {
        if next == 0 {
            return 0.0;
        }
        // 同じ語が何度も出ても、1 回と数える（表を数えるときと同じ）
        let words = left.far.iter().enumerate().filter(|(index, word)| {
            **word != 0 && !left.far.iter().take(*index).any(|other| other == *word)
        });
        let score: f32 = words.map(|(_, word)| self.far.get(*word, next)).sum();
        (score * self.weights.far)
            .max(-self.weights.far_cap)
            .min(0.0)
    }

    /// すぐ隣り合う 2 語の点数。内容語と助詞・助動詞などの組だけにあり、減点にもなる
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

/// 左の内容語を、この単語の後ろへ渡す値に直す
#[must_use]
pub fn carry(previous: LeftWords, data: &DicdataElement) -> LeftWords {
    previous.followed_by(role(&data.word, data.lcid))
}
