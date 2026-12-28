//! 変換する読みのすぐ左に確定した単語の続きとして変換する（本家に無い。ADR-038）
//!
//! 確定した文の終わりと読みをつなげて 1 度に変換し、左の表記だけを確定したとおりに固定したときと
//! 同じ点数になるようにする。左の終わりを作れる単語の並びを先に数えておき、
//! - 読みの先頭から始まる単語には、左の最後の単語につながる点数を始点に入れる。
//! - 左の途中から読みへまたがる単語（「気に」の後の「いって」に対する「気に入っ」）は、
//!   左に入る分を除いて、読みの先頭から始まる単語として足す。

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use swift_utils::{Character, StringUtils, character_count, characters};

use super::affinity::{LeftWords, Role, carry, homophone, role};
use super::dicdata_store::{DicdataStore, IndexRange};
use super::dicdata_store_state::DicdataStoreState;
use super::entry::{CIDData, DicdataElement, DicdataElementMetadata, MIDData};
use crate::PValue;
use crate::conversion_algorithms::{LatticeIndex, LatticeNode, LatticeRange, RegisteredNode};
use crate::input_management::{ComposingText, InputStyle};

/// 作り直す左の終わりの、読みの長さの上限。辞書の語がまたがるのは近くの数語なので、長くは見ない
const RUBY_LIMIT: usize = 10;
/// 1 つの位置で残す、単語の並びの数の上限
pub(super) const PATH_LIMIT: usize = 8;
/// [`DicdataStore::reading_value`] で覚える読みの数の上限。超えたら全部捨てる
const READING_VALUE_LIMIT: usize = 4096;

/// ある位置までの単語の並びのうち、次の単語の点数に効くものだけ
#[derive(Clone, Copy, Debug)]
pub(super) struct Path {
    pub(super) rcid: i64,
    pub(super) role: Role,
    pub(super) left: LeftWords,
    pub(super) value: PValue,
}

impl Path {
    /// 文頭
    pub(super) const START: Self = Self {
        rcid: CIDData::Bos.cid(),
        role: Role::Break,
        left: LeftWords::EMPTY,
        value: 0.0,
    };

    /// 次の単語から見て同じ並びか
    pub(super) fn continues_as(&self, other: &Self) -> bool {
        self.rcid == other.rcid && self.role == other.role && self.left == other.left
    }
}

/// 左の終わりを作れる単語の並び
#[derive(Debug)]
pub struct LeftContext {
    words: Vec<DicdataElement>,
    /// 最後の文節の意味の番号
    mid: i64,
    /// 左の終わりの読み
    ruby: Vec<Character>,
    /// 左の終わりまでの並び。いちばん良いものの点数を 0 にする
    pub(super) ends: Vec<Path>,
    /// 左の途中の位置（読みの文字数）と、そこから左の終わりまでの表記と、そこまでの並び
    middles: Vec<(usize, String, Vec<Path>)>,
}

fn value_without_learning(data: &DicdataElement) -> PValue {
    if data.metadata.contains(DicdataElementMetadata::IS_LEARNED) {
        data.base_value
    } else {
        data.value()
    }
}

fn join(characters: &[Character]) -> String {
    characters.iter().map(Character::as_str).collect()
}

/// 点数の高い順に並べて入れる。次の単語から見て同じ並びは、良いほうだけを残す
fn push_path(paths: &mut Vec<Path>, path: Path) {
    push_path_of(paths, path, |path| path);
}

/// [`push_path`] と同じ。並びに、ほかの情報を添えたもの
fn push_path_of<T>(paths: &mut Vec<T>, new: T, path_of: impl Fn(&T) -> &Path) {
    let path = *path_of(&new);
    if let Some(index) = paths
        .iter()
        .position(|other| path_of(other).continues_as(&path))
    {
        if paths
            .get(index)
            .is_some_and(|other| path_of(other).value >= path.value)
        {
            return;
        }
        paths.remove(index);
    }
    let at = paths
        .iter()
        .position(|other| path_of(other).value < path.value)
        .unwrap_or(paths.len());
    paths.insert(at, new);
    paths.truncate(PATH_LIMIT);
}

impl DicdataStore {
    /// 変換する読みの左に確定した単語を決める。本家の辞書では使わない
    pub(crate) fn set_left(&mut self, words: &[DicdataElement], state: &mut DicdataStoreState) {
        self.left = None;
        if words.is_empty() || !self.uses_scoring() {
            return;
        }
        let known = self.last_left.take().filter(|left| left.words == words);
        let failures = crate::file_system::read_failures();
        let left = known.or_else(|| self.build_left(words, state).map(Arc::new));
        if failures == crate::file_system::read_failures() {
            self.last_left.clone_from(&left);
        }
        self.left = left;
    }

    pub(crate) fn clear_left(&mut self) {
        self.left = None;
    }

    pub(crate) fn left(&self) -> Option<Arc<LeftContext>> {
        self.left.clone()
    }

    /// 読みの最初の文節との、意味のつながりを見る相手。左の文が無ければ文末（点数は 0）
    pub(crate) fn left_mid(&self) -> i64 {
        self.left
            .as_ref()
            .map_or(MIDData::Eos.mid(), |left| left.mid)
    }

    /// 並びの後ろに単語が続くときに足す点数（単語そのものの点数は含まない）
    pub(super) fn link(&mut self, path: &Path, data: &DicdataElement) -> PValue {
        let next = role(&data.word, data.lcid);
        path.value
            + self.get_cc_value(path.rcid, data.lcid)
            + self.get_neighbor_value(path.role, next)
            + self.get_affinity_value(&path.left, next)
            + self.get_far_value(&path.left, homophone(data))
    }

    /// 並びのうち、単語が続くといちばん良いものの、点数と左の内容語
    fn best_link(&mut self, paths: &[Path], data: &DicdataElement) -> Option<(PValue, LeftWords)> {
        paths
            .iter()
            .map(|path| (self.link(path, data), path.left))
            .reduce(|a, b| if b.0 > a.0 { b } else { a })
    }

    /// 読みの先頭から始まる単語の始点
    pub(super) fn start_node(&mut self, node: &LatticeNode) -> RegisteredNode {
        let Some(left) = self.left.clone() else {
            return RegisteredNode::bos_node();
        };
        let (value, words) = self.best_link(&left.ends, &node.data).unwrap_or_default();
        let bos = self.get_cc_value(CIDData::Bos.cid(), node.data.lcid);
        RegisteredNode::after_left(value - bos, words)
    }

    /// 読みの先頭から始まる単語に、左の文のために足す点数。左の文が無ければ 0
    pub(crate) fn get_left_value(&mut self, data: &DicdataElement) -> PValue {
        let Some(left) = self.left.clone() else {
            return 0.0;
        };
        let link = self.best_link(&left.ends, data);
        link.map_or(0.0, |(value, _)| value) - self.get_cc_value(CIDData::Bos.cid(), data.lcid)
    }

    /// 読み `text` の `start` 文字目から始まり、`ends` の範囲の文字で終わる単語と、その読みの終わり
    fn words_from(
        &mut self,
        text: &str,
        start: usize,
        ends: Option<Range<usize>>,
        state: &mut DicdataStoreState,
    ) -> Vec<(DicdataElement, usize)> {
        let mut composing_text = ComposingText::default();
        composing_text.insert_str_at_cursor_position(text, &InputStyle::Direct);
        let range: IndexRange = (start, ends);
        let left = self.left.take();
        let nodes = self.lookup_dicdata(&composing_text, None, Some(&range), false, state);
        self.left = left;
        nodes
            .into_iter()
            .filter(|node| !self.should_be_removed_node(node))
            .filter_map(|node| match node.range.end_index() {
                LatticeIndex::Surface(end) => Some((node.data, end)),
                LatticeIndex::Input(_) => None,
            })
            .collect()
    }

    /// `ruby` だけを文頭から文末まで変換したときの、最良の経路の点と表記（ADR-053）。辞書・ユーザー辞書と、
    /// `ruby` より短い読みの学習語で作る。読みが同じ学習語は数えない。作れないときは `None`。
    /// 結果は、学習やユーザー辞書が変わるまで覚える
    pub(super) fn reading_value(
        &mut self,
        ruby: &str,
        state: &mut DicdataStoreState,
    ) -> Option<(PValue, String)> {
        if let Some(value) = state.learning_memory_manager.reading_values.get(ruby) {
            return value.clone();
        }
        let failures = crate::file_system::read_failures();
        let text = ruby.to_hiragana();
        let count = character_count(&text);
        let mut positions: BTreeMap<usize, Vec<(Path, String)>> = BTreeMap::new();
        positions.insert(0, vec![(Path::START, String::new())]);
        for index in 0..count {
            let Some(paths) = positions.get(&index).cloned() else {
                continue;
            };
            let words = if index == 0 {
                // 読み全体の長さの語だけは、学習を使わずに引く
                let mut words = if count > 1 {
                    self.words_from(&text, 0, Some(0..count - 1), state)
                } else {
                    Vec::new()
                };
                let ignored = state.learning_memory_manager.ignored;
                state.learning_memory_manager.ignored = true;
                words.extend(self.words_from(&text, 0, Some(count - 1..count), state));
                state.learning_memory_manager.ignored = ignored;
                words
            } else {
                self.words_from(&text, index, None, state)
            };
            for (data, end) in words {
                if end <= index || end > count {
                    continue;
                }
                let next = role(&data.word, data.lcid);
                for (path, text) in &paths {
                    let path = Path {
                        rcid: data.rcid,
                        role: next,
                        left: carry(path.left, &data),
                        value: self.link(path, &data) + data.value(),
                    };
                    let text = format!("{text}{}", data.word);
                    push_path_of(positions.entry(end).or_default(), (path, text), |way| {
                        &way.0
                    });
                }
            }
        }
        let value = positions
            .remove(&count)
            .unwrap_or_default()
            .into_iter()
            .map(|(path, text)| (path.value + self.get_eos_value(path.rcid), text))
            .reduce(|a, b| if b.0 > a.0 { b } else { a });
        if failures != crate::file_system::read_failures() {
            return value;
        }
        let values = &mut state.learning_memory_manager.reading_values;
        if values.len() >= READING_VALUE_LIMIT {
            values.clear();
        }
        values.insert(ruby.to_owned(), value.clone());
        value
    }

    /// 学習は確定した文をまとめて 1 語で覚え、大きな点を足す。そのままでは左の終わりの品詞が分からず、
    /// 読みへまたがる語が負けるので、覚えた語は、辞書の語だけで左を作れないときに点を足さずに使う。
    fn build_left(
        &mut self,
        words: &[DicdataElement],
        state: &mut DicdataStoreState,
    ) -> Option<LeftContext> {
        self.build_left_from(words, false, state)
            .or_else(|| self.build_left_from(words, true, state))
    }

    fn build_left_from(
        &mut self,
        words: &[DicdataElement],
        use_learned: bool,
        state: &mut DicdataStoreState,
    ) -> Option<LeftContext> {
        let is_usable = |data: &DicdataElement| {
            use_learned || !data.metadata.contains(DicdataElementMetadata::IS_LEARNED)
        };
        // 終わりの数語だけを作り直す
        let mut split = words.len();
        let mut count = 0;
        for word in words.iter().rev() {
            let length = character_count(&word.ruby);
            if length == 0
                || word.word.is_empty()
                // 最後の語は、長くても作り直す（文をまとめて覚えた語のことがある）
                || (count > 0 && count + length > RUBY_LIMIT)
            {
                break;
            }
            split -= 1;
            count += length;
        }
        let (before, tail) = words.split_at_checked(split)?;
        let start = before.last().map_or(Path::START, |last| Path {
            rcid: last.rcid,
            role: role(&last.word, last.lcid),
            left: before.iter().fold(LeftWords::EMPTY, carry),
            value: 0.0,
        });
        let surface: String = tail.iter().map(|word| word.word.as_str()).collect();
        let ruby: String = tail.iter().map(|word| word.ruby.as_str()).collect();
        let ruby = ruby.to_hiragana();

        // 位置（読みの文字数・表記のバイト数）ごとの並び。前から順に伸ばす
        let mut positions: BTreeMap<(usize, usize), Vec<Path>> = BTreeMap::new();
        positions.insert((0, 0), vec![start]);
        // 確定した単語の並びは、辞書に無い単語（覚えた語など）があっても必ず入れる
        let mut committed = BTreeMap::new();
        let mut at = (0, 0);
        for word in tail {
            let end = at.0 + character_count(&word.ruby);
            committed.insert(at, (word.clone(), end));
            at = (end, at.1 + word.word.len());
        }
        for index in 0..count {
            let here: Vec<((usize, usize), Vec<Path>)> = positions
                .range((index, 0)..(index + 1, 0))
                .map(|(&position, paths)| (position, paths.clone()))
                .collect();
            if here.is_empty() {
                continue;
            }
            let found = self.words_from(&ruby, index, None, state);
            for (position, paths) in here {
                let rest = surface.get(position.1..).unwrap_or_default();
                for (data, end) in committed.get(&position).into_iter().chain(&found) {
                    if !is_usable(data) {
                        continue;
                    }
                    let byte_end = position.1 + data.word.len();
                    if data.word.is_empty()
                        || !rest.starts_with(&data.word)
                        || (*end == count) != (byte_end == surface.len())
                    {
                        continue;
                    }
                    let next = role(&data.word, data.lcid);
                    for path in &paths {
                        let value = self.link(path, data) + value_without_learning(data);
                        push_path(
                            positions.entry((*end, byte_end)).or_default(),
                            Path {
                                rcid: data.rcid,
                                role: next,
                                left: carry(path.left, data),
                                value,
                            },
                        );
                    }
                }
            }
        }

        let mut ends = positions.remove(&(count, surface.len()))?;
        // 句点を打たずに文が終わっていて、読みは次の文かもしれない
        for path in ends.clone() {
            let value = path.value + self.get_eos_value(path.rcid);
            push_path(
                &mut ends,
                Path {
                    value,
                    // 文が変わっても、離れた語は忘れない
                    left: path.left.followed_by(Role::Break),
                    ..Path::START
                },
            );
        }
        let best = ends.first()?.value;
        let normalize = |paths: &mut Vec<Path>| {
            for path in paths {
                path.value -= best;
            }
        };
        normalize(&mut ends);
        let middles = positions
            .into_iter()
            .map(|((index, byte), mut paths)| {
                normalize(&mut paths);
                let rest = surface.get(byte..).unwrap_or_default().to_owned();
                (index, rest, paths)
            })
            .collect();
        Some(LeftContext {
            words: words.to_vec(),
            mid: words
                .iter()
                .rfind(|word| Self::include_mm_value_calculation(word))
                .map_or(MIDData::Eos.mid(), |word| word.mid),
            ruby: characters(&ruby),
            ends,
            middles,
        })
    }

    /// 左の途中から読みへまたがる単語を、読みの先頭から始まる単語にしたもの
    pub(super) fn nodes_across_left(
        &mut self,
        composing_text: &ComposingText,
        surface_range: &IndexRange,
        state: &mut DicdataStoreState,
    ) -> Vec<LatticeNode> {
        let Some(left) = self.left.clone() else {
            return Vec::new();
        };
        let count = left.ruby.len();
        let target = composing_text.convert_target();
        let ends = surface_range
            .1
            .clone()
            .unwrap_or_else(|| 0..character_count(target));
        let ends = count + ends.start..count + ends.end;
        let text = join(&left.ruby) + target;
        let mut nodes = Vec::new();
        let mut found: Option<(usize, Vec<(DicdataElement, usize)>)> = None;
        for (index, rest, paths) in &left.middles {
            if found.as_ref().is_none_or(|(start, _)| start != index) {
                let words = self.words_from(&text, *index, Some(ends.clone()), state);
                found = Some((*index, words));
            }
            let Some((_, words)) = &found else {
                continue;
            };
            for (data, end) in words {
                let Some(word) = data.word.strip_prefix(rest).filter(|word| !word.is_empty())
                else {
                    continue;
                };
                let Some((value, before)) = self.best_link(paths, data) else {
                    continue;
                };
                let ruby = characters(&data.ruby);
                let ruby = join(ruby.get(count - index..).unwrap_or_default());
                // 左に入る分を除いた残りの品詞。終わりが助詞などなら分からないので、名詞とみなす
                let lcid = if matches!(role(word, data.rcid), Role::Content(_)) {
                    data.rcid
                } else {
                    CIDData::一般名詞.cid()
                };
                let mut part = data.clone();
                part.word = word.to_owned();
                part.ruby = ruby;
                part.lcid = lcid;
                // 意味は左の語も含めた 1 語のものなので、左とのつながりは見ない
                part.mid = MIDData::Eos.mid();
                part.metadata = DicdataElementMetadata::EMPTY;
                let value = value - self.get_cc_value(CIDData::Bos.cid(), lcid);
                let range = LatticeRange::Surface {
                    from: 0,
                    to: (end - count) as isize,
                };
                let mut node = LatticeNode::new(part, range);
                node.from_learned = data.metadata.contains(DicdataElementMetadata::IS_LEARNED);
                node.prevs.push(RegisteredNode::after_left(value, before));
                nodes.push(node);
            }
        }
        nodes
    }
}
