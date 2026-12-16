//! `affinity-build <表を足す前の Dictionary> <出力先のフォルダー> <1 行 1 文の文章>...`
//!
//! 辞書の単語と接続で文章を区切り、回数から次の表を作る（`engine/rust/DECISIONS.md` の ADR-036・ADR-037・ADR-039）。
//! 元の文章は `data/README.md` にある。
//!
//! - `affinity.bin`: 内容語の組の得点と、隣り合う内容語と助詞・助動詞などの組の得点と、
//!   離れた内容語から見て、同じ読みの名詞のうちで合う・合わない名詞の得点。辞書に入れて配る
//! - `words.bin`: 単語の点数に足す値。`dictionary-build` が使う

use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use dictionary::format::{read_connection, read_rows, word_key};
use kana_kanji_converter::dictionary_management::affinity::{
    homophone, homophone_key, key, role, tables_to_bytes, Role, ScoreTable,
};
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata,
};
use rayon::prelude::*;

/// 内容語の組: これより少ない組は使わない
const CONTENT_MINIMUM_COUNT: u32 = 10;
/// 内容語の組: 得点がこれより低い組は使わない
const CONTENT_MINIMUM_SCORE: f64 = 1.0;
/// 内容語の組: 回数から引く値
const CONTENT_DISCOUNT: f64 = 0.75;
/// 内容語の組: 回数の少ない組の得点を下げる強さ
const CONTENT_SHRINKAGE: f64 = 10.0;
/// 隣り合う組: 回数と見込みの両方に足す値。大きいほど、回数の少ない組の得点が 0 に近づく
const NEIGHBOR_SMOOTHING: f64 = 10.0;
/// 隣り合う組: 得点の大きさがこれより小さい組は使わない
const NEIGHBOR_MINIMUM_SCORE: f64 = 0.5;
/// 隣り合う組: 1 度も出ない組の減点は、両方の語がこの回数以上のときだけ調べる
const NEIGHBOR_UNSEEN_COUNT: f64 = 1000.0;
/// 離れた組: 数える内容語の数。直近の内容語は含めない。すぐ前の文の語も、話題が同じことが多いので数える
const FAR_WORDS: usize = 12;
/// 離れた組: これより少ない組は、数を合わせた後に使わない
const FAR_MINIMUM_COUNT: u32 = 2;
/// 離れた組: 同じ読みの名詞のどれかが、この回数以上出たときだけ比べる
const FAR_SEEN_COUNT: f64 = 15.0;
/// 離れた組: どちらの語も、これより少なければ使わない
const FAR_WORD_COUNT: f64 = 50.0;
/// 離れた組: 回数と見込みの両方に足す値
const FAR_SMOOTHING: f64 = 3.0;
/// 離れた組: いちばん合う語との得点の差がこれより小さければ使わない
const FAR_MINIMUM_SCORE: f64 = 1.0;
/// 離れた組: 割合の違いが偶然でない度合い（対数尤度比）がこれより小さければ使わない
const FAR_MINIMUM_LIKELIHOOD: f64 = 20.0;
/// 離れた組: 同じ読みでいちばん点数の高い名詞より、これより低い名詞は比べない
const FAR_VALUE_RANGE: f32 = 6.0;
/// 離れた組: 点数がこれより低い名詞は比べない
const FAR_MINIMUM_VALUE: f32 = -17.0;
/// 単語の点数を、文章での割合に近づける強さ
const WORD_RATE: f64 = 0.5;
/// 単語: 回数の少ない語の値を下げる強さ
const WORD_SHRINKAGE: f64 = 100.0;
/// 単語の点数に足す値の上限
const WORD_LIMIT: f64 = 3.0;
/// 単語の点数に足す値がこれより小さければ足さない
const WORD_MINIMUM: f64 = 0.06;
/// 1 度に区切る文の数。組を数える間のメモリーを抑える
const SENTENCES_PER_PART: usize = 3_000_000;
/// 1 つの表記で使う品詞の数。点数の高い順
const WORDS_PER_SURFACE: usize = 8;
/// 辞書に無い文字の点数
const UNKNOWN_VALUE: f32 = -20.0;
/// 辞書に無い文字の品詞（記号,一般）
const UNKNOWN_CID: usize = 5;
/// 辞書に無い文字と文頭の単語の番号
const UNKNOWN_WORD: u32 = 0;

/// 2 つの番号か鍵の組と、その回数。組の順に並べる
type Counts = Vec<((u32, u32), u32)>;

/// 番号を付けた単語
struct Entry {
    surface: String,
    lcid: i64,
    rcid: i64,
    /// 読みの違う語を合わせた、品詞の中での割合（対数をとる前。辞書の点数から求める）
    weight: f64,
}

#[derive(Clone, Copy)]
struct Word {
    lcid: usize,
    rcid: usize,
    value: f32,
    role: Role,
    id: u32,
}

#[derive(Clone, Copy)]
struct Node {
    start: usize,
    previous: usize,
    rcid: usize,
    value: f32,
    role: Role,
    id: u32,
}

/// 同じ読みの、漢字のある名詞の組。中の値は、語の鍵と、離れた内容語との相性を見るための鍵
struct Homophones {
    groups: Vec<Vec<(u32, u32)>>,
    /// 語の鍵ごとの、入っている組の番号
    groups_of: HashMap<u32, Vec<usize>>,
}

impl Homophones {
    fn load(dictionary: &Path) -> Result<Self, Box<dyn Error>> {
        // 並び順で結果が変わらないよう、順序のある表に入れる
        let mut readings = BTreeMap::<String, BTreeMap<u32, f32>>::new();
        for row in read_rows(dictionary)? {
            let data = DicdataElement::new(
                &row.word,
                &row.ruby,
                row.lcid,
                row.rcid,
                0,
                0.0,
                0.0,
                DicdataElementMetadata::EMPTY,
            );
            if row.value < FAR_MINIMUM_VALUE || homophone(&data) == 0 {
                continue;
            }
            let value = readings
                .entry(row.ruby)
                .or_default()
                .entry(key(&row.word))
                .or_insert(row.value);
            *value = value.max(row.value);
        }
        let groups: Vec<Vec<(u32, u32)>> = readings
            .iter()
            .filter_map(|(ruby, words)| {
                let best = words.values().copied().fold(f32::MIN, f32::max);
                let words: Vec<(u32, u32)> = words
                    .iter()
                    .filter(|(_, value)| **value >= best - FAR_VALUE_RANGE)
                    .map(|(word, _)| (*word, homophone_key(*word, ruby)))
                    .collect();
                (words.len() > 1).then_some(words)
            })
            .collect();
        let mut groups_of = HashMap::<u32, Vec<usize>>::new();
        for (index, group) in groups.iter().enumerate() {
            for (word, _) in group {
                groups_of.entry(*word).or_default().push(index);
            }
        }
        Ok(Self { groups, groups_of })
    }
}

/// 1 つの文にあるもの
struct Found {
    content: Vec<(u32, u32)>,
    neighbors: Vec<(u32, u32)>,
    words: Vec<u32>,
}

struct Segmenter {
    entries: Vec<Entry>,
    surfaces: crawdad::Trie,
    words: Vec<Vec<Word>>,
    connections: Vec<Vec<f32>>,
}

impl Segmenter {
    fn load(dictionary: &Path) -> Result<Self, Box<dyn Error>> {
        let mut surfaces = BTreeMap::<String, Vec<(Word, f64)>>::new();
        for row in read_rows(dictionary)? {
            if row.word.is_empty() {
                continue;
            }
            let role = role(&row.word, row.lcid);
            let (lcid, rcid, value) = (row.lcid as usize, row.rcid as usize, row.value);
            let words = surfaces.entry(row.word).or_default();
            // 読みが違うだけの語は、点数が高いほうだけ残す
            if let Some(word) = words
                .iter_mut()
                .find(|(w, _)| w.lcid == lcid && w.rcid == rcid)
            {
                word.0.value = word.0.value.max(value);
                word.1 += f64::from(value).exp();
            } else {
                let word = Word {
                    lcid,
                    rcid,
                    value,
                    role,
                    id: UNKNOWN_WORD,
                };
                words.push((word, f64::from(value).exp()));
            }
        }
        let trie = crawdad::Trie::from_keys(surfaces.keys()).map_err(|e| e.to_string())?;
        let mut entries = vec![Entry {
            surface: String::new(),
            lcid: CIDData::Bos.cid(),
            rcid: CIDData::Bos.cid(),
            weight: 0.0,
        }];
        let words = surfaces
            .into_iter()
            .map(|(surface, mut words)| {
                words.sort_by(|a, b| b.0.value.total_cmp(&a.0.value));
                for (word, weight) in &mut words {
                    word.id = entries.len() as u32;
                    entries.push(Entry {
                        surface: surface.clone(),
                        lcid: word.lcid as i64,
                        rcid: word.rcid as i64,
                        weight: *weight,
                    });
                }
                words.truncate(WORDS_PER_SURFACE);
                words.into_iter().map(|(word, _)| word).collect()
            })
            .collect();
        let count = CIDData::extended_count();
        let connections = (0..count)
            .map(|rcid| {
                if rcid as i64 == CIDData::TOTAL_COUNT {
                    return Ok(Vec::new());
                }
                read_connection(dictionary, rcid, count)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            entries,
            surfaces: trie,
            words,
            connections,
        })
    }

    /// いちばん点数が高い区切り方の単語を、後ろから順に返す
    fn words(&self, sentence: &str) -> Vec<(u32, Role)> {
        let chars: Vec<char> = sentence.chars().collect();
        let mut ends: Vec<Vec<Node>> = vec![Vec::new(); chars.len() + 1];
        ends[0].push(Node {
            start: 0,
            previous: 0,
            rcid: CIDData::Bos.cid() as usize,
            value: 0.0,
            role: Role::Break,
            id: UNKNOWN_WORD,
        });
        for start in 0..chars.len() {
            let (done, rest) = ends.split_at_mut(start + 1);
            let previous = &done[start];
            if previous.is_empty() {
                continue;
            }
            let mut add = |length: usize, word: &Word| {
                let (at, value) = previous
                    .iter()
                    .map(|node| node.value + self.connections[node.rcid][word.lcid])
                    .enumerate()
                    .fold(
                        (0, f32::MIN),
                        |best, next| if next.1 > best.1 { next } else { best },
                    );
                let node = Node {
                    start,
                    previous: at,
                    rcid: word.rcid,
                    value: value + word.value,
                    role: word.role,
                    id: word.id,
                };
                let nodes = &mut rest[length - 1];
                match nodes.iter_mut().find(|other| other.rcid == node.rcid) {
                    Some(other) if node.value > other.value => *other = node,
                    Some(_) => {}
                    None => nodes.push(node),
                }
            };
            for (id, length) in self
                .surfaces
                .common_prefix_search(chars[start..].iter().copied())
            {
                for word in &self.words[id as usize] {
                    add(length, word);
                }
            }
            add(
                1,
                &Word {
                    lcid: UNKNOWN_CID,
                    rcid: UNKNOWN_CID,
                    value: UNKNOWN_VALUE,
                    role: Role::Break,
                    id: UNKNOWN_WORD,
                },
            );
        }

        let mut words = Vec::new();
        let mut end = chars.len();
        let mut at = ends[end]
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.value.total_cmp(&b.1.value))
            .map_or(0, |(at, _)| at);
        while end > 0 {
            let node = ends[end][at];
            words.push((node.id, node.role));
            (end, at) = (node.start, node.previous);
        }
        words
    }

    /// 文を区切り、内容語の組（鍵）と、隣り合う内容語と助詞・助動詞などの組（番号）と、
    /// 内容語の並び（鍵）を返す
    fn pairs(&self, sentence: &str, seen: &[AtomicU32]) -> Found {
        let mut words = self.words(sentence);
        words.reverse();
        let (mut content, mut neighbors) = (Vec::new(), Vec::new());
        let mut left = None;
        for (id, role) in &words {
            seen[*id as usize].fetch_add(1, Ordering::Relaxed);
            match role {
                Role::Content(right) => {
                    content.extend(left.map(|left| (left, *right)));
                    left = Some(*right);
                }
                Role::Function(_) => {}
                Role::Break => left = None,
            }
        }
        for pair in words.windows(2) {
            if let [(left, Role::Content(_)), (right, Role::Function(_))]
            | [(left, Role::Function(_)), (right, Role::Content(_))] = pair
            {
                neighbors.push((*left, *right));
            }
        }
        let words = words
            .iter()
            .filter_map(|(_, role)| match role {
                Role::Content(key) => Some(*key),
                _ => None,
            })
            .collect();
        Found {
            content,
            neighbors,
            words,
        }
    }
}

/// 文にある、離れた内容語と名詞の組（鍵）。`before` はすぐ前の文の内容語
fn far_pairs(before: &[u32], words: &[u32], homophones: &Homophones) -> Vec<(u32, u32)> {
    let all = [before, words].concat();
    let mut pairs = Vec::new();
    for (at, right) in all.iter().enumerate().skip(before.len().max(2)) {
        if !homophones.groups_of.contains_key(right) {
            continue;
        }
        let lefts = &all[at.saturating_sub(FAR_WORDS + 1)..at - 1];
        for (index, left) in lefts.iter().enumerate() {
            // 同じ語が何度も出ても、1 回と数える。`right` と同じ語も数え、繰り返す語の表記がそろうようにする
            if !lefts[..index].contains(left) {
                pairs.push((*left, *right));
            }
        }
    }
    pairs
}

fn add(counts: &mut Counts, mut pairs: Vec<(u32, u32)>) {
    pairs.par_sort_unstable();
    counts.extend(
        pairs
            .chunk_by(|a, b| a == b)
            .map(|same| (same[0], same.len() as u32)),
    );
    counts.par_sort_unstable();
    *counts = counts
        .chunk_by(|a, b| a.0 == b.0)
        .map(|same| (same[0].0, same.iter().map(|(_, count)| count).sum()))
        .collect();
}

/// 内容語の組の得点。回数を、2 語が無関係なときの見込みと比べる（PMI）
fn content_scores(counts: &Counts) -> Vec<(u32, u32, f32)> {
    let mut left = HashMap::<u32, f64>::new();
    let mut right = HashMap::<u32, f64>::new();
    let mut total = 0.0;
    for ((l, r), count) in counts {
        let count = f64::from(*count);
        *left.entry(*l).or_default() += count;
        *right.entry(*r).or_default() += count;
        total += count;
    }
    counts
        .iter()
        .filter(|(_, count)| *count >= CONTENT_MINIMUM_COUNT)
        .filter_map(|((l, r), count)| {
            let count = f64::from(*count);
            let expected = left.get(l)? * right.get(r)? / total;
            let score =
                ((count - CONTENT_DISCOUNT) / expected).ln() * count / (count + CONTENT_SHRINKAGE);
            (score >= CONTENT_MINIMUM_SCORE).then_some((*l, *r, score as f32))
        })
        .collect()
}

/// 鍵が同じ語をまとめた、隣り合う組の片側
#[derive(Default)]
struct Side {
    is_content: bool,
    total: f64,
    /// 品詞ごとの回数
    classes: BTreeMap<i64, f64>,
}

/// 隣り合う組の得点。回数を、品詞のつながりだけから決まる見込みと比べる。見込みがあるのに
/// 出てこない組は減点になる
fn neighbor_scores(counts: &Counts, entries: &[Entry]) -> Vec<(u32, u32, f32)> {
    let key = |entry: &Entry| match role(&entry.surface, entry.lcid) {
        Role::Content(key) => Some((key, true)),
        Role::Function(key) => Some((key, false)),
        Role::Break => None,
    };
    let mut pairs = HashMap::<(u32, u32), f64>::new();
    let mut left = HashMap::<u32, Side>::new();
    let mut right = HashMap::<u32, Side>::new();
    let mut classes = HashMap::<(i64, i64), f64>::new();
    let mut left_classes = HashMap::<i64, f64>::new();
    let mut right_classes = HashMap::<i64, f64>::new();
    for ((l, r), count) in counts {
        let (l, r) = (&entries[*l as usize], &entries[*r as usize]);
        let (Some((l_key, l_content)), Some((r_key, r_content))) = (key(l), key(r)) else {
            continue;
        };
        let count = f64::from(*count);
        *pairs.entry((l_key, r_key)).or_default() += count;
        for (sides, key, is_content, cid) in [
            (&mut left, l_key, l_content, l.rcid),
            (&mut right, r_key, r_content, r.lcid),
        ] {
            let side = sides.entry(key).or_default();
            side.is_content = is_content;
            side.total += count;
            *side.classes.entry(cid).or_default() += count;
        }
        *classes.entry((l.rcid, r.lcid)).or_default() += count;
        *left_classes.entry(l.rcid).or_default() += count;
        *right_classes.entry(r.lcid).or_default() += count;
    }
    let score = |count: f64, l: &Side, r: &Side| {
        let mut expected = 0.0;
        for (l_cid, l_count) in &l.classes {
            for (r_cid, r_count) in &r.classes {
                if let Some(both) = classes.get(&(*l_cid, *r_cid)) {
                    expected +=
                        l_count * r_count * both / (left_classes[l_cid] * right_classes[r_cid]);
                }
            }
        }
        let score = ((count + NEIGHBOR_SMOOTHING) / (expected + NEIGHBOR_SMOOTHING)).ln();
        (score.abs() >= NEIGHBOR_MINIMUM_SCORE).then_some(score as f32)
    };
    let mut scores: Vec<(u32, u32, f32)> = pairs
        .par_iter()
        .filter_map(|((l, r), count)| Some((*l, *r, score(*count, &left[l], &right[r])?)))
        .collect();
    let often = |sides: &HashMap<u32, Side>| -> Vec<u32> {
        sides
            .iter()
            .filter(|(_, side)| side.total >= NEIGHBOR_UNSEEN_COUNT)
            .map(|(key, _)| *key)
            .collect()
    };
    let (often_left, often_right) = (often(&left), often(&right));
    scores.par_extend(often_left.par_iter().flat_map_iter(|l| {
        let (pairs, left, right, score) = (&pairs, &left, &right, &score);
        often_right.iter().filter_map(move |r| {
            let (l_side, r_side) = (&left[l], &right[r]);
            if l_side.is_content == r_side.is_content || pairs.contains_key(&(*l, *r)) {
                return None;
            }
            Some((*l, *r, score(0.0, l_side, r_side)?))
        })
    }));
    // 表の中身を、並列の進み方に左右されないようにする
    scores.par_sort_unstable_by_key(|(l, r, _)| (*l, *r));
    scores
}

/// 離れた組の得点。左の語があるときの割合が、ふだんの割合よりどれだけ多いかを同じ読みの名詞どうしで比べ、
/// いちばん合う語との差を減点にする。いちばん合う語には、次に合う語との差を足す
fn far_scores(counts: &Counts, homophones: &Homophones) -> Vec<(u32, u32, f32)> {
    let mut left_totals = HashMap::<u32, f64>::new();
    let mut right_totals = HashMap::<u32, f64>::new();
    for ((l, r), count) in counts {
        *left_totals.entry(*l).or_default() += f64::from(*count);
        *right_totals.entry(*r).or_default() += f64::from(*count);
    }
    let lefts: Vec<&[((u32, u32), u32)]> = counts.chunk_by(|a, b| a.0 .0 == b.0 .0).collect();
    lefts
        .par_iter()
        .flat_map_iter(|pairs| {
            let left = pairs[0].0 .0;
            let mut scores = Vec::new();
            if left_totals[&left] < FAR_WORD_COUNT {
                return scores;
            }
            let found: HashMap<u32, f64> = pairs
                .iter()
                .map(|((_, r), count)| (*r, f64::from(*count)))
                .collect();
            let mut groups: Vec<usize> = pairs
                .iter()
                .filter(|(_, count)| f64::from(*count) >= FAR_SEEN_COUNT)
                .flat_map(|((_, r), _)| &homophones.groups_of[r])
                .copied()
                .collect();
            groups.sort_unstable();
            groups.dedup();
            for group in groups {
                far_group_scores(
                    left,
                    &homophones.groups[group],
                    &found,
                    &right_totals,
                    &mut scores,
                );
            }
            scores
        })
        .collect()
}

/// 1 つの左の語と、同じ読みの名詞の組 1 つの得点を足す
fn far_group_scores(
    left: u32,
    group: &[(u32, u32)],
    found: &HashMap<u32, f64>,
    totals: &HashMap<u32, f64>,
    scores: &mut Vec<(u32, u32, f32)>,
) {
    let of = |counts: &HashMap<u32, f64>, word: u32| counts.get(&word).copied().unwrap_or(0.0);
    let words: Vec<(f64, f64)> = group
        .iter()
        .map(|(word, _)| (of(found, *word), of(totals, *word)))
        .collect();
    let count_sum: f64 = words.iter().map(|word| word.0).sum();
    let total_sum: f64 = words.iter().map(|word| word.1).sum();
    let score = |(count, total): (f64, f64)| {
        let expected = total * count_sum / total_sum;
        ((count + FAR_SMOOTHING) / (expected + FAR_SMOOTHING)).ln()
    };
    let Some(best) = (0..words.len()).reduce(|a, b| {
        if score(words[b]) > score(words[a]) {
            b
        } else {
            a
        }
    }) else {
        return;
    };
    let best_word = words[best];
    let mut closest = f64::NEG_INFINITY;
    for (word, (_, homophone)) in words.iter().zip(group) {
        let difference = score(*word) - score(best_word);
        if difference > -FAR_MINIMUM_SCORE || word.1 < FAR_WORD_COUNT {
            continue;
        }
        // この語といちばん合う語の 2 つで、割合がふだんと同じときの見込みと比べる
        let count = word.0 + best_word.0;
        let part = |(found, total): (f64, f64)| {
            if found > 0.0 {
                found * (found * (word.1 + best_word.1) / (count * total)).ln()
            } else {
                0.0
            }
        };
        if 2.0 * (part(*word) + part(best_word)) >= FAR_MINIMUM_LIKELIHOOD {
            scores.push((left, *homophone, difference as f32));
            closest = closest.max(difference);
        }
    }
    // いちばん合う語には、次に合う語との差を足す。ほかの左の語からの減点と打ち消し合う
    if closest.is_finite() {
        scores.push((left, group[best].1, -closest as f32));
    }
}

/// 単語の点数に足す値。品詞の中での割合を、辞書の点数と文章の回数とで比べる
fn word_scores(entries: &[Entry], seen: &[AtomicU32]) -> Vec<(u32, u32, f32)> {
    let mut weights = HashMap::<i64, f64>::new();
    let mut counts = HashMap::<i64, f64>::new();
    let seen = || {
        seen.iter()
            .map(|count| f64::from(count.load(Ordering::Relaxed)))
    };
    for (entry, count) in entries.iter().zip(seen()) {
        *weights.entry(entry.lcid).or_default() += entry.weight;
        *counts.entry(entry.lcid).or_default() += count;
    }
    entries
        .iter()
        .zip(seen())
        .skip(1)
        .filter(|(_, count)| *count > 0.0)
        .filter_map(|(entry, count)| {
            let in_text = count / counts[&entry.lcid];
            let in_dictionary = entry.weight / weights[&entry.lcid];
            let score = (WORD_RATE * (in_text / in_dictionary).ln() * count
                / (count + WORD_SHRINKAGE))
                .clamp(-WORD_LIMIT, WORD_LIMIT);
            let (left, right) = word_key(&entry.surface, entry.lcid, entry.rcid);
            (score.abs() >= WORD_MINIMUM).then_some((left, right, score as f32))
        })
        .collect()
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [dictionary, out, texts @ ..] = arguments.as_slice() else {
        return Err("usage: affinity-build <Dictionary> <out directory> <text>...".into());
    };
    let segmenter = Segmenter::load(dictionary)?;
    let homophones = Homophones::load(dictionary)?;
    let seen: Vec<AtomicU32> = segmenter
        .entries
        .iter()
        .map(|_| AtomicU32::new(0))
        .collect();
    let (mut content, mut neighbors, mut far) = (Counts::new(), Counts::new(), Counts::new());
    for path in texts {
        let text = fs::read_to_string(path)?;
        let lines: Vec<&str> = text.lines().collect();
        for part in lines.chunks(SENTENCES_PER_PART) {
            let found: Vec<Found> = part
                .par_iter()
                .map(|line| segmenter.pairs(line, &seen))
                .collect();
            add(
                &mut content,
                found.iter().flat_map(|one| &one.content).copied().collect(),
            );
            add(
                &mut neighbors,
                found
                    .iter()
                    .flat_map(|one| &one.neighbors)
                    .copied()
                    .collect(),
            );
            let far_found = (0..found.len()).into_par_iter().flat_map_iter(|at| {
                let before = at
                    .checked_sub(1)
                    .map_or(&[][..], |before| &found[before].words);
                far_pairs(before, &found[at].words, &homophones)
            });
            add(&mut far, far_found.collect());
        }
        println!(
            "{}: {} sentences, {} content pairs, {} neighbors and {} far pairs so far",
            path.display(),
            lines.len(),
            content.len(),
            neighbors.len(),
            far.len()
        );
    }
    far.retain(|(_, count)| *count >= FAR_MINIMUM_COUNT);

    let content = content_scores(&content);
    let neighbors = neighbor_scores(&neighbors, &segmenter.entries);
    let far = far_scores(&far, &homophones);
    let words = word_scores(&segmenter.entries, &seen);
    println!(
        "tables: {} content pairs, {} neighbors, {} far pairs, {} words",
        content.len(),
        neighbors.len(),
        far.len(),
        words.len()
    );
    let table =
        tables_to_bytes(&[&content, &neighbors, &far].map(|pairs| ScoreTable::build(pairs)));
    fs::write(out.join("affinity.bin"), table)?;
    fs::write(
        out.join("words.bin"),
        tables_to_bytes(&[ScoreTable::build(&words)]),
    )?;
    Ok(())
}
