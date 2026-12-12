//! `InputManagement/InputTable.swift`
//!
//! 入力方式の表と、右から（最後に入力した要素から）引く接尾辞トライ。

use std::collections::{BTreeSet, HashMap, HashSet};
use std::iter::Rev;
use std::slice::Iter;
use std::sync::{Arc, OnceLock};

use swift_utils::{Character, StringUtils, characters, nfc};

use super::input_piece::{InputPiece, Modifier};
use super::input_tables;

/// `InputTable.KeyElement`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum KeyElement {
    Piece(InputPiece),
    Any1,
}

/// `InputTable.ValueElement`
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ValueElement {
    Character(Character),
    Any1,
}

/// キーが重複したときのエラー（Swift の `OrderedDictionary(uniqueKeysWithValues:)` は停止する）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateKeyError(pub Vec<KeyElement>);

impl std::fmt::Display for DuplicateKeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "duplicate key in input table: {:?}", self.0)
    }
}

impl std::error::Error for DuplicateKeyError {}

/// `OrderedDictionary<[KeyElement], [ValueElement]>`: 入れた順を保つ辞書。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputTableMap {
    entries: Vec<(Vec<KeyElement>, Vec<ValueElement>)>,
    index: HashMap<Vec<KeyElement>, usize>,
}

impl InputTableMap {
    /// `init(uniqueKeysWithValues:)`。キーが重複したら `Err`。
    ///
    /// # Errors
    /// 同じキーが 2 度出てきたとき。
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

    /// `merge(_:uniquingKeysWith: { first, _ in first })`: 既にあるキーは元の値を残し、無いキーは末尾へ足す。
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

    /// `map[key] = value`: 既にあるキーは位置を保ったまま値だけ置き換え、無いキーは末尾へ足す。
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

    /// 入れた順の要素。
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

/// `TrieNode`（`.node(output:charChildren:separatorChild:any1Child:keyChildren:)`）
#[derive(Clone, Debug, Default)]
struct TrieNode {
    output: Option<Vec<ValueElement>>,
    char_children: HashMap<Character, TrieNode>,
    separator_child: Option<Box<TrieNode>>,
    any1_child: Option<Box<TrieNode>>,
    key_children: HashMap<KeySignature, TrieNode>,
}

impl TrieNode {
    /// 逆順にしたキーを再帰的に入れ、キーの終わりで出力を置く。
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
                // 元のとおり、規則側の署名は `intention` を使わず `input` で作る。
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

    /// このノードの出力。`.any1` は `state.resolved_any1` で置き換える（解決できなければ落とす）。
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

/// 深さ（大きいほど良い）→ any1 の数（少ないほど良い）→ key の一致数（多いほど良い）。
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

/// `InputTable`
#[derive(Clone, Debug)]
pub struct InputTable {
    base_mapping: InputTableMap,
    unstable_suffixes: HashSet<Vec<Character>>,
    max_unstable_suffix_length: usize,
    max_key_count: usize,
    /// キーは NFC に正規化した文字列（Swift の `String` キーは正規等価で比べるため）。
    possible_nexts: HashMap<String, Vec<String>>,
    trie_root: TrieNode,
}

/// `InputTable.Ordering`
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
    /// `init(baseMapping:)`
    ///
    /// # Panics
    /// 文字だけで作ったキーの文字列が（正規等価も含めて）重複するとき。Swift は
    /// `Dictionary(uniqueKeysWithValues:)` で停止する。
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
        // INFALLIBLE 以外の panic: 元も重複キーで停止する。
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

    /// `init(baseMapping: [[KeyElement]: [ValueElement]])`（Dictionary 版）。列の順を入れた順とする。
    ///
    /// # Errors
    /// 同じキーが 2 度出てきたとき（Swift の Dictionary リテラルは重複で停止する）。
    pub fn from_pairs(
        pairs: impl IntoIterator<Item = (Vec<KeyElement>, Vec<ValueElement>)>,
    ) -> Result<Self, DuplicateKeyError> {
        Ok(Self::new(InputTableMap::from_unique_pairs(pairs)?))
    }

    /// `init(tables:order:)`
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

    /// `InputTable.empty`
    #[must_use]
    pub fn empty() -> Arc<Self> {
        static TABLE: OnceLock<Arc<InputTable>> = OnceLock::new();
        Arc::clone(TABLE.get_or_init(|| Arc::new(Self::new(InputTableMap::default()))))
    }

    /// `InputTable.defaultRomanToKana`
    #[must_use]
    pub fn default_roman_to_kana() -> Arc<Self> {
        static TABLE: OnceLock<Arc<InputTable>> = OnceLock::new();
        Arc::clone(TABLE.get_or_init(|| {
            Arc::new(Self::new(
                input_tables::default_roman_to_kana_piece_map().clone(),
            ))
        }))
    }

    /// `InputTable.defaultAZIK`
    #[must_use]
    pub fn default_azik() -> Arc<Self> {
        static TABLE: OnceLock<Arc<InputTable>> = OnceLock::new();
        Arc::clone(
            TABLE.get_or_init(|| {
                Arc::new(Self::new(input_tables::default_azik_piece_map().clone()))
            }),
        )
    }

    /// `InputTable.defaultKanaJIS`
    #[must_use]
    pub fn default_kana_jis() -> Arc<Self> {
        static TABLE: OnceLock<Arc<InputTable>> = OnceLock::new();
        Arc::clone(TABLE.get_or_init(|| {
            Arc::new(Self::new(
                input_tables::default_kana_jis_piece_map().clone(),
            ))
        }))
    }

    /// `InputTable.defaultKanaUS`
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

    /// `possibleNexts[prefix]`。元の `[String: [String]]` と同じく正規等価で引く。
    /// 値の並びは、元は Dictionary の列挙順（実行ごとに変わる）。ここでは表に出てきた順。
    #[must_use]
    pub fn possible_nexts(&self, prefix: &str) -> Option<&[String]> {
        self.possible_nexts
            .get(nfc(prefix).as_ref())
            .map(Vec::as_slice)
    }

    /// 最長一致。`.any1` は具体的な辺が無いときの代替としてだけたどる。
    /// 同じ深さでは any1 の少ない方、次に key の一致が多い方を採る。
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
            // 1) 具体的な辺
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
                    // 実際の入力の文字の規則を先に、次に key の規則を試す。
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

            // 2) `.any1` の代替（解決済みの文字と同じときだけ）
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

    /// ローマ字・カタカナの入力列を仮名へ変換した結果。
    #[must_use]
    pub fn applied(&self, current_text: &[Character], added: &InputPiece) -> Vec<Character> {
        let mut current_text = current_text.to_vec();
        self.apply(&mut current_text, added);
        current_text
    }

    /// `buffer` の末尾を直接書き換え、削除した文字数を返す。
    pub fn apply(&self, buffer: &mut Vec<Character>, added: &InputPiece) -> usize {
        let best = Self::match_greedy(&self.trie_root, buffer, added, self.max_key_count);

        if let Some(best) = best
            && let Some(kana) = best.node.output_value(&best.state)
        {
            let delete_count = best.depth.saturating_sub(1);
            if delete_count > 0 {
                // best.depth - 1 <= buffer.len() は pieceAt が保証する。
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
