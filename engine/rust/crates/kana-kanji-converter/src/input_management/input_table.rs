use std::collections::{BTreeSet, HashMap, HashSet};
use std::iter::Rev;
use std::slice::Iter;
use std::sync::{Arc, OnceLock};

use swift_utils::{Character, StringUtils, characters, nfc};

use super::input_piece::{InputPiece, Modifier};
use super::input_tables;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum KeyElement {
    Piece(InputPiece),
    Any1,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ValueElement {
    Character(Character),
    Any1,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateKeyError(pub Vec<KeyElement>);

impl std::fmt::Display for DuplicateKeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "duplicate key in input table: {:?}", self.0)
    }
}

impl std::error::Error for DuplicateKeyError {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputTableMap {
    entries: Vec<(Vec<KeyElement>, Vec<ValueElement>)>,
    index: HashMap<Vec<KeyElement>, usize>,
}

impl InputTableMap {
    pub fn from_unique_pairs(
        pairs: impl IntoIterator<Item = (Vec<KeyElement>, Vec<ValueElement>)>,
    ) -> Result<Self, DuplicateKeyError> {
        let mut map = Self::default();
        for (key, value) in pairs {
            if map.index.contains_key(&key) {
                return Err(DuplicateKeyError(key));
            }
            map.index.insert(key.clone(), map.entries.len());
            map.entries.push((key, value));
        }
        Ok(map)
    }

    pub fn merge_keeping_first(
        &mut self,
        other: impl IntoIterator<Item = (Vec<KeyElement>, Vec<ValueElement>)>,
    ) {
        for (key, value) in other {
            if !self.index.contains_key(&key) {
                self.index.insert(key.clone(), self.entries.len());
                self.entries.push((key, value));
            }
        }
    }

    pub fn insert(&mut self, key: Vec<KeyElement>, value: Vec<ValueElement>) {
        if let Some(&i) = self.index.get(&key) {
            if let Some(entry) = self.entries.get_mut(i) {
                entry.1 = value;
            }
        } else {
            self.index.insert(key.clone(), self.entries.len());
            self.entries.push((key, value));
        }
    }

    #[must_use]
    pub fn entries(&self) -> &[(Vec<KeyElement>, Vec<ValueElement>)] {
        &self.entries
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn get(&self, key: &[KeyElement]) -> Option<&[ValueElement]> {
        self.index
            .get(key)
            .and_then(|&i| self.entries.get(i))
            .map(|(_, v)| v.as_slice())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct KeySignature {
    input: Character,
    modifiers: BTreeSet<Modifier>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State {
    resolved_any1: Option<InputPiece>,
}

#[derive(Clone, Debug, Default)]
struct TrieNode {
    output: Option<Vec<ValueElement>>,
    char_children: HashMap<Character, TrieNode>,
    separator_child: Option<Box<TrieNode>>,
    any1_child: Option<Box<TrieNode>>,
    key_children: HashMap<KeySignature, TrieNode>,
}

impl TrieNode {
    fn add(&mut self, mut reversed_key: Rev<Iter<'_, KeyElement>>, output: &[ValueElement]) {
        let Some(head) = reversed_key.next() else {
            self.output = Some(output.to_vec());
            return;
        };
        match head {
            KeyElement::Any1 => {
                self.any1_child
                    .get_or_insert_with(Box::default)
                    .add(reversed_key, output);
            }
            KeyElement::Piece(InputPiece::Character(c)) => {
                self.char_children
                    .entry(c.clone())
                    .or_default()
                    .add(reversed_key, output);
            }
            KeyElement::Piece(InputPiece::CompositionSeparator) => {
                self.separator_child
                    .get_or_insert_with(Box::default)
                    .add(reversed_key, output);
            }
            KeyElement::Piece(InputPiece::Key {
                input, modifiers, ..
            }) => {
                let sig = KeySignature {
                    input: input.clone(),
                    modifiers: modifiers.clone(),
                };
                self.key_children
                    .entry(sig)
                    .or_default()
                    .add(reversed_key, output);
            }
        }
    }

    fn has_output(&self) -> bool {
        self.output.is_some()
    }

    fn output_value(&self, state: &State) -> Option<Vec<Character>> {
        self.output.as_ref().map(|output| {
            output
                .iter()
                .filter_map(|elem| match elem {
                    ValueElement::Character(c) => Some(c.clone()),
                    ValueElement::Any1 => match &state.resolved_any1 {
                        Some(InputPiece::Character(c)) => Some(c.clone()),
                        Some(InputPiece::Key {
                            intention, input, ..
                        }) => Some(intention.clone().unwrap_or_else(|| input.clone())),
                        Some(InputPiece::CompositionSeparator) | None => None,
                    },
                })
                .collect()
        })
    }
}

struct Frame<'a> {
    node: &'a TrieNode,
    state: State,
    depth: usize,
    any1: usize,
    key_exact: usize,
}

struct Best<'a> {
    node: &'a TrieNode,
    state: State,
    depth: usize,
    any1: usize,
    key_exact: usize,
}

fn better(depth: usize, any1: usize, key_exact: usize, than: Option<&Best<'_>>) -> bool {
    let Some(cur) = than else {
        return true;
    };
    depth > cur.depth
        || (depth == cur.depth
            && (any1 < cur.any1 || (any1 == cur.any1 && key_exact > cur.key_exact)))
}

fn consider<'a>(
    node: &'a TrieNode,
    state: State,
    depth: usize,
    any1: usize,
    key_exact: usize,
    best: &mut Option<Best<'a>>,
    stack: &mut Vec<Frame<'a>>,
) {
    if node.has_output() && better(depth, any1, key_exact, best.as_ref()) {
        *best = Some(Best {
            node,
            state: state.clone(),
            depth,
            any1,
            key_exact,
        });
    }
    stack.push(Frame {
        node,
        state,
        depth,
        any1,
        key_exact,
    });
}

#[derive(Clone, Debug)]
pub struct InputTable {
    base_mapping: InputTableMap,
    unstable_suffixes: HashSet<Vec<Character>>,
    max_unstable_suffix_length: usize,
    max_key_count: usize,
    possible_nexts: HashMap<String, Vec<String>>,
    trie_root: TrieNode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ordering {
    LastInputWins,
}

fn chars_of_key(key: &[KeyElement]) -> impl Iterator<Item = &Character> {
    key.iter().filter_map(|element| match element {
        KeyElement::Piece(InputPiece::Character(c)) => Some(c),
        _ => None,
    })
}

fn join(chars: &[Character]) -> String {
    chars.iter().map(Character::as_str).collect()
}

impl InputTable {
    #[must_use]
    #[expect(
        clippy::panic,
        reason = "Swift の Dictionary(uniqueKeysWithValues:) は重複で停止する。同じ条件で停止する"
    )]
    pub fn new(base_mapping: InputTableMap) -> Self {
        let mut unstable_suffixes: HashSet<Vec<Character>> = HashSet::new();
        for (pieces, _) in base_mapping.entries() {
            for i in 0..pieces.len() {
                let prefix = pieces.get(..=i).unwrap_or_default();
                unstable_suffixes.insert(chars_of_key(prefix).cloned().collect());
            }
        }
        let mut katakana_changes: Vec<(String, String)> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for (key, value) in base_mapping.entries() {
            let chars: Vec<Character> = chars_of_key(key).cloned().collect();
            if chars.len() != key.len() {
                continue;
            }
            let value_chars: Vec<Character> = value
                .iter()
                .filter_map(|v| match v {
                    ValueElement::Character(c) => Some(c.clone()),
                    ValueElement::Any1 => None,
                })
                .collect();
            let key_string = join(&chars);
            if !seen.insert(nfc(&key_string).into_owned()) {
                panic!("Dictionary(uniqueKeysWithValues:) found duplicate keys: {key_string}");
            }
            katakana_changes.push((key_string, join(&value_chars).as_str().to_katakana()));
        }
        let max_key_count = base_mapping
            .entries()
            .iter()
            .map(|(k, _)| k.len())
            .max()
            .unwrap_or(0);
        let mut possible_nexts: HashMap<String, Vec<String>> = HashMap::new();
        for (key, value) in &katakana_changes {
            let key_chars = characters(key);
            for prefix_count in 1..key_chars.len() {
                let prefix = join(key_chars.get(..prefix_count).unwrap_or_default());
                possible_nexts
                    .entry(nfc(&prefix).into_owned())
                    .or_default()
                    .push(value.clone());
            }
        }
        let mut trie_root = TrieNode::default();
        for (key, value) in base_mapping.entries() {
            trie_root.add(key.iter().rev(), value);
        }
        let max_unstable_suffix_length = unstable_suffixes.iter().map(Vec::len).max().unwrap_or(0);
        Self {
            base_mapping,
            unstable_suffixes,
            max_unstable_suffix_length,
            max_key_count,
            possible_nexts,
            trie_root,
        }
    }

    pub fn from_pairs(
        pairs: impl IntoIterator<Item = (Vec<KeyElement>, Vec<ValueElement>)>,
    ) -> Result<Self, DuplicateKeyError> {
        Ok(Self::new(InputTableMap::from_unique_pairs(pairs)?))
    }

    #[must_use]
    pub fn from_tables(tables: &[Self], order: Ordering) -> Self {
        let mut map = InputTableMap::default();
        match order {
            Ordering::LastInputWins => {
                for table in tables {
                    for (k, v) in table.base_mapping.entries() {
                        map.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        Self::new(map)
    }

    #[must_use]
    pub fn empty() -> Arc<Self> {
        static TABLE: OnceLock<Arc<InputTable>> = OnceLock::new();
        Arc::clone(TABLE.get_or_init(|| Arc::new(Self::new(InputTableMap::default()))))
    }

    #[must_use]
    pub fn default_roman_to_kana() -> Arc<Self> {
        static TABLE: OnceLock<Arc<InputTable>> = OnceLock::new();
        Arc::clone(TABLE.get_or_init(|| {
            Arc::new(Self::new(
                input_tables::default_roman_to_kana_piece_map().clone(),
            ))
        }))
    }

    #[must_use]
    pub fn default_azik() -> Arc<Self> {
        static TABLE: OnceLock<Arc<InputTable>> = OnceLock::new();
        Arc::clone(
            TABLE.get_or_init(|| {
                Arc::new(Self::new(input_tables::default_azik_piece_map().clone()))
            }),
        )
    }

    #[must_use]
    pub fn default_kana_jis() -> Arc<Self> {
        static TABLE: OnceLock<Arc<InputTable>> = OnceLock::new();
        Arc::clone(TABLE.get_or_init(|| {
            Arc::new(Self::new(
                input_tables::default_kana_jis_piece_map().clone(),
            ))
        }))
    }

    #[must_use]
    pub fn default_kana_us() -> Arc<Self> {
        static TABLE: OnceLock<Arc<InputTable>> = OnceLock::new();
        Arc::clone(
            TABLE.get_or_init(|| {
                Arc::new(Self::new(input_tables::default_kana_us_piece_map().clone()))
            }),
        )
    }

    #[must_use]
    pub fn base_mapping(&self) -> &InputTableMap {
        &self.base_mapping
    }

    #[must_use]
    pub fn unstable_suffixes(&self) -> &HashSet<Vec<Character>> {
        &self.unstable_suffixes
    }

    #[must_use]
    pub fn max_unstable_suffix_length(&self) -> usize {
        self.max_unstable_suffix_length
    }

    #[must_use]
    pub fn max_key_count(&self) -> usize {
        self.max_key_count
    }

    #[must_use]
    pub fn possible_nexts(&self, prefix: &str) -> Option<&[String]> {
        self.possible_nexts
            .get(nfc(prefix).as_ref())
            .map(Vec::as_slice)
    }

    fn match_greedy<'a>(
        root: &'a TrieNode,
        buffer: &[Character],
        added: &InputPiece,
        max_key_count: usize,
    ) -> Option<Best<'a>> {
        let mut best: Option<Best<'a>> = None;

        let piece_at = |depth: usize| -> Option<InputPiece> {
            if depth == 0 {
                return Some(added.clone());
            }
            let idx = buffer.len().checked_sub(depth)?;
            buffer.get(idx).map(|c| InputPiece::Character(c.clone()))
        };

        let mut stack: Vec<Frame<'a>> = Vec::with_capacity(max_key_count.max(2));
        stack.push(Frame {
            node: root,
            state: State::default(),
            depth: 0,
            any1: 0,
            key_exact: 0,
        });

        while let Some(top) = stack.pop() {
            if top.depth >= max_key_count {
                continue;
            }
            let Some(piece) = piece_at(top.depth) else {
                continue;
            };
            match &piece {
                InputPiece::Character(c) => {
                    if let Some(next) = top.node.char_children.get(c) {
                        consider(
                            next,
                            top.state.clone(),
                            top.depth + 1,
                            top.any1,
                            top.key_exact,
                            &mut best,
                            &mut stack,
                        );
                    }
                }
                InputPiece::CompositionSeparator => {
                    if let Some(next) = top.node.separator_child.as_deref() {
                        consider(
                            next,
                            top.state.clone(),
                            top.depth + 1,
                            top.any1,
                            top.key_exact,
                            &mut best,
                            &mut stack,
                        );
                    }
                }
                InputPiece::Key {
                    intention,
                    input,
                    modifiers,
                } => {
                    let ch = intention.as_ref().unwrap_or(input);
                    if let Some(next) = top.node.char_children.get(ch) {
                        consider(
                            next,
                            top.state.clone(),
                            top.depth + 1,
                            top.any1,
                            top.key_exact,
                            &mut best,
                            &mut stack,
                        );
                    }
                    let sig = KeySignature {
                        input: ch.clone(),
                        modifiers: modifiers.clone(),
                    };
                    if let Some(next) = top.node.key_children.get(&sig) {
                        consider(
                            next,
                            top.state.clone(),
                            top.depth + 1,
                            top.any1,
                            top.key_exact + 1,
                            &mut best,
                            &mut stack,
                        );
                    }
                }
            }

            if top.state.resolved_any1.as_ref().unwrap_or(&piece) == &piece
                && let Some(next_any) = top.node.any1_child.as_deref()
            {
                let mut new_state = top.state.clone();
                if new_state.resolved_any1.is_none() {
                    new_state.resolved_any1 = Some(piece.clone());
                }
                consider(
                    next_any,
                    new_state,
                    top.depth + 1,
                    top.any1 + 1,
                    top.key_exact,
                    &mut best,
                    &mut stack,
                );
            }
        }
        best
    }

    #[must_use]
    pub fn applied(&self, current_text: &[Character], added: &InputPiece) -> Vec<Character> {
        let mut current_text = current_text.to_vec();
        self.apply(&mut current_text, added);
        current_text
    }

    pub fn apply(&self, buffer: &mut Vec<Character>, added: &InputPiece) -> usize {
        let best = Self::match_greedy(&self.trie_root, buffer, added, self.max_key_count);

        if let Some(best) = best
            && let Some(kana) = best.node.output_value(&best.state)
        {
            let delete_count = best.depth.saturating_sub(1);
            if delete_count > 0 {
                buffer.truncate(buffer.len() - delete_count);
            }
            buffer.extend(kana);
            return delete_count;
        }

        match added {
            InputPiece::Character(ch) => buffer.push(ch.clone()),
            InputPiece::CompositionSeparator => {}
            InputPiece::Key {
                intention, input, ..
            } => buffer.push(intention.clone().unwrap_or_else(|| input.clone())),
        }
        0
    }
}
