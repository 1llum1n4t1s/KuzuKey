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

const RUBY_LIMIT: usize = 10;
pub(super) const PATH_LIMIT: usize = 8;
const READING_VALUE_LIMIT: usize = 4096;

#[derive(Clone, Copy, Debug)]
pub(super) struct Path {
    pub(super) rcid: i64,
    pub(super) role: Role,
    pub(super) left: LeftWords,
    pub(super) value: PValue,
}

impl Path {
    pub(super) const START: Self = Self {
        rcid: CIDData::Bos.cid(),
        role: Role::Break,
        left: LeftWords::EMPTY,
        value: 0.0,
    };

    pub(super) fn continues_as(&self, other: &Self) -> bool {
        self.rcid == other.rcid && self.role == other.role && self.left == other.left
    }
}

#[derive(Debug)]
pub struct LeftContext {
    words: Vec<DicdataElement>,
    mid: i64,
    ruby: Vec<Character>,
    pub(super) ends: Vec<Path>,
    middles: Vec<(usize, String, Vec<Path>)>,
}

impl LeftContext {
    pub(crate) fn follows_same_words(&self, other: &Self) -> bool {
        self.words == other.words
    }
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

fn push_path(paths: &mut Vec<Path>, path: Path) {
    push_path_of(paths, path, |path| path);
}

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

    pub(crate) fn forget_left(&mut self) {
        self.last_left = None;
    }

    pub(crate) fn clear_left(&mut self) {
        self.left = None;
    }

    pub(crate) fn left(&self) -> Option<Arc<LeftContext>> {
        self.left.clone()
    }

    pub(crate) fn left_mid(&self) -> i64 {
        self.left
            .as_ref()
            .map_or(MIDData::Eos.mid(), |left| left.mid)
    }

    pub(super) fn link(&mut self, path: &Path, data: &DicdataElement) -> PValue {
        let next = role(&data.word, data.lcid);
        path.value
            + self.get_cc_value(path.rcid, data.lcid)
            + self.get_neighbor_value(path.role, next)
            + self.get_affinity_value(&path.left, next)
            + self.get_far_value(&path.left, homophone(data))
    }

    fn best_link(&mut self, paths: &[Path], data: &DicdataElement) -> Option<(PValue, LeftWords)> {
        paths
            .iter()
            .map(|path| (self.link(path, data), path.left))
            .reduce(|a, b| if b.0 > a.0 { b } else { a })
    }

    pub(super) fn start_node(&mut self, node: &LatticeNode) -> RegisteredNode {
        let Some(left) = self.left.clone() else {
            return RegisteredNode::bos_node();
        };
        let (value, words) = self.best_link(&left.ends, &node.data).unwrap_or_default();
        let bos = self.get_cc_value(CIDData::Bos.cid(), node.data.lcid);
        RegisteredNode::after_left(value - bos, words)
    }

    pub(crate) fn get_left_value(&mut self, data: &DicdataElement) -> PValue {
        let Some(left) = self.left.clone() else {
            return 0.0;
        };
        let link = self.best_link(&left.ends, data);
        link.map_or(0.0, |(value, _)| value) - self.get_cc_value(CIDData::Bos.cid(), data.lcid)
    }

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
        let mut split = words.len();
        let mut count = 0;
        for word in words.iter().rev() {
            let length = character_count(&word.ruby);
            if length == 0 || word.word.is_empty() || (count > 0 && count + length > RUBY_LIMIT) {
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

        let mut positions: BTreeMap<(usize, usize), Vec<Path>> = BTreeMap::new();
        positions.insert((0, 0), vec![start]);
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
        for path in ends.clone() {
            let value = path.value + self.get_eos_value(path.rcid);
            push_path(
                &mut ends,
                Path {
                    value,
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
        if character_count(&text) != count + character_count(target) {
            return Vec::new();
        }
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
                let lcid = if matches!(role(word, data.rcid), Role::Content(_)) {
                    data.rcid
                } else {
                    CIDData::一般名詞.cid()
                };
                let mut part = data.clone();
                part.word = word.to_owned();
                part.ruby = ruby;
                part.lcid = lcid;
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
