//! 決まった変換の区切りを保ったまま、覚えた表記を選び直す（本家に無い。ADR-053）
//!
//! 覚えた語の点数には上限がある（[`DicdataStore::learned_value`]）ので、区切りの違う文には割り込まないが、
//! 同じ区切りの中で選び直した表記も負けることがある。そこで、最良の並びの連続する単語と読みがちょうど同じ
//! 覚えた語だけを候補に加え、覆う単語 1 つごとに `learned` を足して、その並びの上だけで選び直す。
//! 足す点は区切りの違う候補との比較に使わないので、上限の働きは変わらない。

use std::collections::HashMap;

use super::affinity::{carry, role};
use super::dicdata_store::DicdataStore;
use super::entry::{CIDData, DicdataElement, DicdataElementMetadata};
use super::left_context::{PATH_LIMIT, Path};
use crate::PValue;
use crate::conversion_algorithms::lattice::Lattice;
use crate::conversion_algorithms::zenzai::PrefixConstraint;
use crate::conversion_algorithms::{LatticeRange, RegisteredNode};

/// 並びの `start` 番目から `end` 番目の手前までの単語に当てる語
struct Spelling {
    start: usize,
    end: usize,
    data: DicdataElement,
    range: LatticeRange,
    value: PValue,
}

/// 選んだ語の番号と、そこまでの点数
#[derive(Clone)]
struct Way {
    path: Path,
    chosen: Vec<(usize, PValue)>,
    /// 並びの表記
    text: Vec<u8>,
}

/// 文の途中までの `text` が、制約の途中か、制約を満たした続きか
fn follows(constraint: &PrefixConstraint, text: &[u8]) -> bool {
    constraint.constraint.starts_with(text)
        || (!constraint.has_eos && text.starts_with(&constraint.constraint))
}

/// 文の途中までの `text` が、利用者の確定した先頭を変えないか
fn keeps_fixed_prefix(constraint: &PrefixConstraint, text: &[u8]) -> bool {
    constraint
        .fixed_prefix
        .and_then(|fixed| constraint.constraint.get(..fixed.byte_count))
        .is_none_or(|fixed| fixed.starts_with(text) || text.starts_with(fixed))
}

/// 覚えた語か、ユーザー辞書の語か
fn is_user_word(data: &DicdataElement) -> bool {
    data.metadata.contains(DicdataElementMetadata::IS_LEARNED)
        || data
            .metadata
            .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY)
}

/// つながり方の近い品詞の組
fn class(cid: i64) -> i64 {
    match CIDData::base(cid) {
        // 形容詞
        11..=146 => 11,
        // 助詞
        147..=368 => 147,
        // 助動詞
        369..=554 => 369,
        // 接続詞・接頭詞・連体詞
        555..=560 | 1315 => 555,
        // 動詞
        561..=1280 => 561,
        // 副詞・名詞
        1281..=1314 => 1281,
        other => other,
    }
}

/// `first` から `last` までの単語を、両端のつながり方を変えずに `learned` に替えられるか
fn fits(
    learned: &DicdataElement,
    first: &DicdataElement,
    last: &DicdataElement,
    single: bool,
) -> bool {
    if single {
        // 1 語どうしは、自立語か付属語かだけを見る（「よく」と「良く」のように、品詞は表記で違うため）
        kind(learned.lcid) == kind(first.lcid) && kind(learned.rcid) == kind(last.rcid)
    } else {
        class(learned.lcid) == class(first.lcid) && class(learned.rcid) == class(last.rcid)
    }
}

/// 自立語・付属語・接頭語の別
fn kind(cid: i64) -> Option<u8> {
    let index = usize::try_from(CIDData::base(cid)).ok()?;
    DicdataStore::word_types().get(index).copied()
}

fn is_same_word(a: &DicdataElement, b: &DicdataElement) -> bool {
    a.word == b.word && a.lcid == b.lcid && a.rcid == b.rcid
}

fn spelling(
    start: usize,
    end: usize,
    data: &DicdataElement,
    range: LatticeRange,
    learned: PValue,
) -> Spelling {
    let mut value = data.value();
    if data.metadata.contains(DicdataElementMetadata::IS_LEARNED) {
        // 覆う単語の数で足すので、同じ範囲を 1 語で替えても、分けて替えても、足す点は同じになる
        value += learned * (end - start) as PValue;
    }
    Spelling {
        start,
        end,
        data: data.clone(),
        range,
        value,
    }
}

/// 続けて並ぶ 2 つの範囲をつないだ範囲。数え方が違うときは `None`
fn joined(left: LatticeRange, right: LatticeRange) -> Option<LatticeRange> {
    match (left, right) {
        (LatticeRange::Surface { from, to: middle }, LatticeRange::Surface { from: next, to })
            if middle == next =>
        {
            Some(LatticeRange::Surface { from, to })
        }
        (LatticeRange::Input { from, to: middle }, LatticeRange::Input { from: next, to })
            if middle == next =>
        {
            Some(LatticeRange::Input { from, to })
        }
        _ => None,
    }
}

impl DicdataStore {
    /// `best` の並びの中で覚えた表記を選び直した並び。変わらなければ `None`。
    /// 点数は、選び直しで良くなった分だけ `best` より高い
    pub(crate) fn respell(
        &mut self,
        best: &RegisteredNode,
        lattice: &Lattice,
        constraint: &PrefixConstraint,
    ) -> Option<RegisteredNode> {
        // 本家の辞書では変えない
        if self.learned == 0.0 {
            return None;
        }
        let learned = self.learned_words(lattice);
        if learned.is_empty() {
            return None;
        }
        let mut nodes = Vec::new();
        let mut head = best;
        while let Some(previous) = head.prev() {
            nodes.push(head);
            head = previous;
        }
        nodes.reverse();
        let mut spellings: Vec<Spelling> = nodes
            .iter()
            .enumerate()
            .map(|(start, node)| {
                spelling(start, start + 1, node.data(), node.range(), self.learned)
            })
            .collect();
        for (start, first) in nodes.iter().enumerate() {
            let mut range = first.range();
            let mut ruby = String::new();
            for (index, last) in nodes.iter().enumerate().skip(start) {
                if index > start {
                    let Some(whole) = joined(range, last.range()) else {
                        break;
                    };
                    range = whole;
                }
                ruby.push_str(&last.data().ruby);
                for data in learned.get(&range).into_iter().flatten() {
                    let same = index == start && is_same_word(data, first.data());
                    if !same
                        && data.ruby == ruby
                        && fits(data, first.data(), last.data(), index == start)
                    {
                        spellings.push(spelling(start, index + 1, data, range, self.learned));
                    }
                }
            }
        }
        let original = spellings.get(..nodes.len())?;
        if original.len() == spellings.len() {
            return None;
        }
        let starts = match self.left() {
            // 左の文の続き。部分確定の続きなら、`head` が確定した語の品詞を持つ
            Some(left) if head.data().rcid == CIDData::Bos.cid() => left.ends.clone(),
            _ => vec![Path {
                rcid: head.data().rcid,
                left: head.left_words(),
                ..Path::START
            }],
        };
        let old = self.best_way(&starts, original, nodes.len(), constraint)?;
        let new = self.best_way(&starts, &spellings, nodes.len(), constraint)?;
        let (Some(&(_, old_value)), Some(&(_, new_value))) = (old.chosen.last(), new.chosen.last())
        else {
            return None;
        };
        if new_value <= old_value || new.chosen.iter().all(|&(index, _)| index < nodes.len()) {
            return None;
        }
        let shift = best.total_value() - old_value;
        let mut node = head.clone();
        for (index, value) in new.chosen {
            let spelling = spellings.get(index)?;
            node = RegisteredNode::new(
                spelling.data.clone(),
                Some(node),
                value + shift,
                spelling.range,
            );
        }
        Some(node)
    }

    /// ラティスにある覚えた語。1 度だけのカタカナは、選び直しに使わない（ADR-040）
    fn learned_words(&self, lattice: &Lattice) -> HashMap<LatticeRange, Vec<DicdataElement>> {
        let mut words: HashMap<LatticeRange, Vec<DicdataElement>> = HashMap::new();
        for nodes in lattice.iter() {
            for node in &nodes {
                let node = node.lock();
                let data = &node.data;
                if !data.metadata.contains(DicdataElementMetadata::IS_LEARNED)
                    || node.one_off_katakana
                    || self.should_be_removed(data)
                {
                    continue;
                }
                let words = words.entry(node.range).or_default();
                // 覚えた直後の語は、ラティスに同じものが何度も入る
                if !words.iter().any(|other| is_same_word(other, data)) {
                    words.push(data.clone());
                }
            }
        }
        words
    }

    /// `spellings` を並べて `count` 個の単語を覆う、いちばん良い並び。最後の点数には文末を含む。
    /// 制約つきの変換と同じく、辞書の語は制約に合う並びにだけ続け、覚えた語とユーザー辞書の語は
    /// 確定した先頭を変えなければ制約の外でも使う
    fn best_way(
        &mut self,
        starts: &[Path],
        spellings: &[Spelling],
        count: usize,
        constraint: &PrefixConstraint,
    ) -> Option<Way> {
        let mut ways: Vec<Vec<Way>> = vec![Vec::new(); count + 1];
        *ways.first_mut()? = starts
            .iter()
            .map(|&path| Way {
                path,
                chosen: Vec::new(),
                text: Vec::new(),
            })
            .collect();
        for start in 0..count {
            let here = std::mem::take(ways.get_mut(start)?);
            for (index, spelling) in spellings.iter().enumerate() {
                if spelling.start != start {
                    continue;
                }
                let data = &spelling.data;
                let last = spelling.end == count;
                for way in &here {
                    let text = [&way.text, data.word.as_bytes()].concat();
                    let keeps = follows(constraint, &text)
                        && (!last || text.starts_with(&constraint.constraint));
                    if !(keeps || is_user_word(data) && keeps_fixed_prefix(constraint, &text)) {
                        continue;
                    }
                    let mut value = self.link(&way.path, data) + spelling.value;
                    if last {
                        value += self.get_eos_value(data.rcid);
                    }
                    let path = Path {
                        rcid: data.rcid,
                        role: role(&data.word, data.lcid),
                        left: carry(way.path.left, data),
                        value,
                    };
                    let next = ways.get_mut(spelling.end)?;
                    if let Some(at) = next.iter().position(|other| {
                        other.path.continues_as(&path)
                            && follows(constraint, &other.text) == follows(constraint, &text)
                    }) {
                        if next.get(at)?.path.value >= value {
                            continue;
                        }
                        next.remove(at);
                    }
                    let at = next
                        .iter()
                        .position(|other| other.path.value < value)
                        .unwrap_or(next.len());
                    let mut chosen = way.chosen.clone();
                    chosen.push((index, value));
                    next.insert(at, Way { path, chosen, text });
                    next.truncate(PATH_LIMIT);
                }
            }
        }
        ways.pop()?.into_iter().next()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::conversion_algorithms::Kana2Kanji;
    use crate::dictionary_management::entry::MIDData;
    use crate::dictionary_management::learning_memory::LearningConfig;
    use crate::dictionary_management::learning_type::LearningType;
    use crate::input_management::{ComposingText, InputStyle};

    /// 1 度だけのカタカナは、点数を書き換えた後でも、文の中の選び直しの候補にならない
    #[test]
    fn a_one_off_katakana_is_not_a_spelling_inside_a_sentence() {
        let dictionary = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../Tests/KanaKanjiConverterModuleTests/DictionaryMock");
        let mut store = DicdataStore::new(&dictionary, false);
        store.learned = 4.0;
        let mut state = store.prepare_state();
        state.update_learning_config(LearningConfig {
            learning_type: LearningType::InputAndOutput,
            max_memory_count: 16,
            memory_url: None,
        });
        state.learning_memory_manager.counts_once = true;
        for word in ["弁当", "弁当", "ベントウ"] {
            state
                .learning_memory_manager
                .update(&[DicdataElement::with_cid(
                    word,
                    "ベントウ",
                    CIDData::一般名詞.cid(),
                    MIDData::一般.mid(),
                    -10.0,
                    0.0,
                    DicdataElementMetadata::EMPTY,
                )]);
        }
        let mut text = ComposingText::new(0, Vec::new(), String::new());
        text.insert_str_at_cursor_position("べんとうで", &InputStyle::Direct);
        let mut converter = Kana2Kanji::new(store);
        let (_, lattice) = converter.kana2lattice_all(&text, 1, false, None, &mut state);
        let words: Vec<String> = converter
            .dicdata_store
            .learned_words(&lattice)
            .into_values()
            .flatten()
            .map(|data| data.word)
            .collect();
        assert_eq!(words, ["弁当"]);
    }
}
