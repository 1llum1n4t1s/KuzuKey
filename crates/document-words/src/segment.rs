//! 辞書の単語と接続で、文章を単語に区切る。

use std::collections::HashMap;
use std::error::Error;
use std::ops::Range;
use std::path::Path;

use dictionary::format::{read_connection, read_rows, Row};
use kana_kanji_converter::dictionary_management::entry::CIDData;

use crate::to_katakana;

/// 1 つの表記で使う単語の数。点数の高い順
const WORDS_PER_SURFACE: usize = 12;
/// 辞書に無い文字か、辞書に無い片仮名・英字の並びの点数
const UNKNOWN_VALUE: f32 = -20.0;
/// 同じ表記の違う読みとの点数の差が、これより小さければ読みは不確か
const SURE_MARGIN: f32 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Noun,
    Prefix,
    Suffix,
    /// 辞書に無い片仮名・漢字・英字の並び
    Unknown,
    Other,
}

impl Kind {
    fn of(lcid: i64) -> Self {
        // IPAdic の品詞番号。数・代名詞・非自立・副詞可能な名詞は、言葉の部品にしない
        match CIDData::base(lcid) {
            560 => Self::Prefix,
            1283..=1285 | 1287..=1294 => Self::Noun,
            1297..=1299 | 1302..=1303 => Self::Suffix,
            _ => Self::Other,
        }
    }

    pub fn is_noun(self) -> bool {
        self != Self::Other
    }
}

/// 区切った単語
#[derive(Debug, Clone)]
pub struct Token<'a> {
    pub text: &'a str,
    /// 片仮名。分からなければ `None`
    pub reading: Option<String>,
    pub kind: Kind,
    /// 同じ表記に、同じくらい使われる違う読みが無い
    pub sure: bool,
}

#[derive(Clone, Copy)]
struct Node {
    start: usize,
    previous: usize,
    rcid: usize,
    value: f32,
    /// 単語の番号。辞書に無い並びは `None`
    row: Option<usize>,
}

pub struct Segmenter {
    /// 表記の順。同じ表記の中は点数の高い順
    rows: Vec<Row>,
    /// 先頭の字ごとの、`rows` の範囲
    starts: HashMap<char, Range<usize>>,
    connections: Vec<Vec<f32>>,
}

fn is_katakana(c: char) -> bool {
    matches!(c, 'ァ'..='ヺ' | 'ー')
}

fn is_hiragana(c: char) -> bool {
    matches!(c, 'ぁ'..='ゖ' | 'ー')
}

fn is_kanji(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{3FFFF}' | '々')
}

/// 途中で区切らない英数字の並び
fn is_latin(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

impl Segmenter {
    pub fn load(dictionary: &Path) -> Result<Self, Box<dyn Error>> {
        let mut rows = read_rows(dictionary)?;
        rows.retain(|row| !row.word.is_empty());
        rows.sort_by(|a, b| {
            a.word
                .cmp(&b.word)
                .then_with(|| b.value.total_cmp(&a.value))
                .then_with(|| a.ruby.cmp(&b.ruby))
        });
        let mut starts = HashMap::<char, Range<usize>>::new();
        for (index, row) in rows.iter().enumerate() {
            if let Some(first) = row.word.chars().next() {
                starts.entry(first).or_insert(index..index).end = index + 1;
            }
        }
        let count = CIDData::extended_count();
        let connections = (0..count)
            .map(|rcid| {
                // 本家の表の予備の行。使う単語は無い
                if rcid as i64 == CIDData::TOTAL_COUNT {
                    return Ok(vec![UNKNOWN_VALUE; count]);
                }
                read_connection(dictionary, rcid, count)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            rows,
            starts,
            connections,
        })
    }

    /// `text` と同じ表記の単語の範囲
    fn words(&self, text: &str, within: &Range<usize>) -> Range<usize> {
        let rows = &self.rows[within.clone()];
        let start = rows.partition_point(|row| row.word.as_str() < text);
        let end = rows.partition_point(|row| row.word.as_str() <= text);
        within.start + start..within.start + end
    }

    /// その表記と読みの単語が辞書にあるか
    pub fn knows(&self, word: &str, reading: &str) -> bool {
        self.words(word, &(0..self.rows.len()))
            .any(|index| self.rows[index].ruby == reading)
    }

    /// いちばん点数が高い区切り方
    pub fn segment<'a>(&self, text: &'a str) -> Vec<Token<'a>> {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let count = chars.len();
        let offset = |at: usize| chars.get(at).map_or(text.len(), |(offset, _)| *offset);
        let mut ends: Vec<Vec<Node>> = vec![Vec::new(); count + 1];
        ends[0].push(Node {
            start: 0,
            previous: 0,
            rcid: CIDData::Bos.cid() as usize,
            value: 0.0,
            row: None,
        });
        for start in 0..count {
            let (done, rest) = ends.split_at_mut(start + 1);
            let previous = &done[start];
            let first = chars[start].1;
            if previous.is_empty() || (start > 0 && is_latin(first) && is_latin(chars[start - 1].1))
            {
                continue;
            }
            let mut add = |end: usize, row: Option<usize>, lcid: usize, rcid: usize, word: f32| {
                let (at, value) = previous
                    .iter()
                    .map(|node| node.value + self.connections[node.rcid][lcid])
                    .enumerate()
                    .fold(
                        (0, f32::MIN),
                        |best, next| if next.1 > best.1 { next } else { best },
                    );
                let node = Node {
                    start,
                    previous: at,
                    rcid,
                    value: value + word,
                    row,
                };
                let nodes = &mut rest[end - start - 1];
                match nodes.iter_mut().find(|other| other.rcid == rcid) {
                    Some(other) if node.value > other.value => *other = node,
                    Some(_) => {}
                    None => nodes.push(node),
                }
            };
            let mut within = self.starts.get(&first).cloned().unwrap_or(0..0);
            for end in start + 1..=count {
                let prefix = &text[offset(start)..offset(end)];
                let rows = &self.rows[within.clone()];
                let from = rows.partition_point(|row| row.word.as_str() < prefix);
                let to = from + rows[from..].partition_point(|row| row.word.starts_with(prefix));
                within = within.start + from..within.start + to;
                if within.is_empty() {
                    break;
                }
                if chars
                    .get(end)
                    .is_some_and(|(_, next)| is_latin(chars[end - 1].1) && is_latin(*next))
                {
                    continue;
                }
                for index in within.clone().take(WORDS_PER_SURFACE) {
                    let row = &self.rows[index];
                    if row.word.len() != prefix.len() {
                        break;
                    }
                    add(
                        end,
                        Some(index),
                        row.lcid as usize,
                        row.rcid as usize,
                        row.value,
                    );
                }
            }
            // 辞書に無い並び。片仮名と英数字は続く限り、それ以外は 1 文字
            let same = |kind: fn(char) -> bool| {
                start + chars[start..].iter().take_while(|(_, c)| kind(*c)).count()
            };
            let noun = CIDData::固有名詞.cid() as usize;
            if is_katakana(first) && (start == 0 || !is_katakana(chars[start - 1].1)) {
                add(same(is_katakana), None, noun, noun, UNKNOWN_VALUE);
            } else if is_latin(first) {
                add(same(is_latin), None, noun, noun, UNKNOWN_VALUE);
            }
            if !is_latin(first) {
                let cid = if is_kanji(first) {
                    noun
                } else {
                    CIDData::記号.cid() as usize
                };
                add(start + 1, None, cid, cid, UNKNOWN_VALUE);
            }
        }

        let mut tokens = Vec::new();
        let mut end = count;
        let mut at = ends[end]
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.value.total_cmp(&b.1.value))
            .map_or(0, |(at, _)| at);
        while end > 0 {
            let Some(node) = ends[end].get(at).copied() else {
                break;
            };
            tokens.push(self.token(&text[offset(node.start)..offset(end)], node.row));
            (end, at) = (node.start, node.previous);
        }
        tokens.reverse();
        tokens
    }

    /// 名詞と格助詞（「を」「に」など）に分けられるか
    fn ends_with_particle(&self, row: &Row) -> bool {
        let all = 0..self.rows.len();
        row.word
            .char_indices()
            .skip(1)
            .filter(|(_, c)| is_hiragana(*c))
            .any(|(at, _)| {
                let (noun, particle) = row.word.split_at(at);
                let Some(reading) = row.ruby.strip_suffix(&to_katakana(particle)) else {
                    return false;
                };
                self.words(particle, &all)
                    .any(|index| matches!(CIDData::base(self.rows[index].lcid), 147..=156))
                    && self.words(noun, &all).any(|index| {
                        self.rows[index].ruby == reading
                            && matches!(CIDData::base(self.rows[index].lcid), 1283..=1314)
                    })
            })
    }

    fn token<'a>(&self, text: &'a str, row: Option<usize>) -> Token<'a> {
        if text.chars().all(is_katakana) {
            return Token {
                text,
                reading: Some(text.to_string()),
                kind: row.map_or(Kind::Unknown, |index| Kind::of(self.rows[index].lcid)),
                sure: true,
            };
        }
        // 辞書の英字の語には、読みが英字のままのものがある
        let known = row
            .map(|index| &self.rows[index])
            .filter(|row| row.ruby.chars().all(is_katakana));
        let Some(row) = known else {
            let word = text.chars().all(|c| is_kanji(c) || is_latin(c));
            return Token {
                text,
                reading: None,
                kind: if word { Kind::Unknown } else { Kind::Other },
                sure: false,
            };
        };
        let sure = self
            .words(text, &(0..self.rows.len()))
            .map(|index| &self.rows[index])
            .filter(|other| other.ruby != row.ruby)
            .all(|other| other.value + SURE_MARGIN < row.value);
        // 記号と数、「ごと」のような仮名だけの接尾、「両方を」のような助詞まで含む名詞は、言葉の部品にしない
        let is_word =
            |c| is_hiragana(c) || is_katakana(c) || is_kanji(c) || c.is_ascii_alphabetic();
        let kind = match Kind::of(row.lcid) {
            Kind::Suffix if text.chars().all(is_hiragana) => Kind::Other,
            Kind::Noun if self.ends_with_particle(row) => Kind::Other,
            kind if text.chars().all(is_word) => kind,
            _ => Kind::Other,
        };
        Token {
            text,
            reading: Some(row.ruby.clone()),
            kind,
            sure,
        }
    }
}
