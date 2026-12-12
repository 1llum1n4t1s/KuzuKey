//! `DictionaryManagement/TypoCorrection.swift`: 入力の誤りを訂正した読みの候補を列挙する。

use std::collections::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

use swift_utils::array_utils::has_prefix;
use swift_utils::{Character, characters, nfc};

use super::trap::{at_ref, sub};
use crate::PValue;
use crate::conversion_algorithms::LatticeIndex;
use crate::input_management::composing_text::{ConvertTargetElement, InputElement};
use crate::input_management::{
    ComposingText, InputPiece, InputStyle, InputStyleManager, InputTable, InputTableID,
};

/// `TypoCorrectionGenerator.ProcessRange`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessRange {
    pub left_index: usize,
    pub right_index_range: Range<usize>,
}

/// `TypoCorrectionGenerator.TypoCandidate`
#[derive(Clone, Debug, PartialEq)]
pub struct TypoCandidate {
    pub input_elements: Vec<InputElement>,
    pub weight: PValue,
}

/// スタックの 1 要素 `(convertTargetElements, count, penalty)`
type StackItem = (Vec<ConvertTargetElement>, usize, PValue);

/// `TypoCorrectionGenerator.next()` が返す `(読み, (endIndex, penalty))`
pub type TypoGeneratorItem = (Vec<Character>, (LatticeIndex, PValue));

/// `struct TypoCorrectionGenerator`
#[derive(Clone, Debug)]
pub struct TypoCorrectionGenerator {
    max_penalty: PValue,
    inputs: Vec<InputElement>,
    range: ProcessRange,
    nodes: Vec<Vec<TypoCandidate>>,
    stack: Vec<StackItem>,
}

/// `[ConvertTargetElement]` の `string` をつないだ文字列
fn joined_string(elements: &[ConvertTargetElement]) -> String {
    elements
        .iter()
        .flat_map(|element| element.string.iter().map(Character::as_str))
        .collect()
}

impl TypoCorrectionGenerator {
    const LENGTHS: [usize; 2] = [0, 1];

    /// `init(inputs:range:)`
    #[must_use]
    pub fn new(inputs: &[InputElement], range: ProcessRange) -> Self {
        let max_penalty: PValue = 3.5 * 3.0;
        let count = range.right_index_range.end - range.left_index;
        let nodes: Vec<Vec<TypoCandidate>> = (0..count)
            .map(|i| {
                Self::LENGTHS
                    .iter()
                    .flat_map(|&k| {
                        let j = i + k;
                        if count <= j {
                            return Vec::new();
                        }
                        Self::get_typo(sub(inputs, range.left_index + i..range.left_index + j + 1))
                    })
                    .collect()
            })
            .collect();
        // 深さ優先で列挙する
        let mut left_convert_target_elements: Vec<ConvertTargetElement> = Vec::new();
        for element in sub(inputs, 0..range.left_index) {
            ComposingText::update_convert_target_elements(
                &mut left_convert_target_elements,
                element,
            );
        }
        let actual_left_convert_target = joined_string(&left_convert_target_elements);

        let stack: Vec<StackItem> = at_ref(&nodes, 0)
            .iter()
            .filter_map(|typo_candidate| {
                let mut convert_target_elements: Vec<ConvertTargetElement> = Vec::new();
                let mut full_convert_target_elements = left_convert_target_elements.clone();
                for element in &typo_candidate.input_elements {
                    ComposingText::update_convert_target_elements(
                        &mut convert_target_elements,
                        element,
                    );
                    ComposingText::update_convert_target_elements(
                        &mut full_convert_target_elements,
                        element,
                    );
                }
                let full_convert_target = joined_string(&full_convert_target_elements);
                let convert_target = joined_string(&convert_target_elements);

                if nfc(&full_convert_target)
                    == nfc(&format!("{actual_left_convert_target}{convert_target}"))
                {
                    Some((
                        convert_target_elements,
                        typo_candidate.input_elements.len(),
                        typo_candidate.weight,
                    ))
                } else {
                    None
                }
            })
            .collect();
        Self {
            max_penalty,
            inputs: inputs.to_vec(),
            range,
            nodes,
            stack,
        }
    }

    /// `check(_:isPrefixOf:)`
    fn check(left: &[ConvertTargetElement], right: &[ConvertTargetElement]) -> bool {
        if left.len() > right.len() {
            // 常に不成立
            false
        } else if left.len() == right.len() {
            let Some(last_index) = left.len().checked_sub(1) else {
                // この場合、両者emptyの配列なのでtrueを返す。
                return true;
            };
            // 最後の1つのエレメントがprefixの関係にあれば成立
            for (lhs, rhs) in sub(left, 0..last_index)
                .iter()
                .zip(sub(right, 0..last_index))
            {
                if lhs != rhs {
                    return false;
                }
            }
            let left_last = at_ref(left, last_index);
            let right_last = at_ref(right, last_index);
            if left_last.input_style != right_last.input_style {
                return false;
            }
            has_prefix(&right_last.string, &left_last.string)
        } else {
            // leftConvertTargetElementsのインデックスの範囲ですべて一致していればprefixが成立
            for (lhs, rhs) in left.iter().zip(sub(right, 0..left.len())) {
                if lhs != rhs {
                    return false;
                }
            }
            true
        }
    }

    /// `target`で始まる場合は到達不可能であることを知らせる
    pub fn set_unreachable_path(&mut self, target: &[Character]) {
        if target.is_empty() {
            return;
        }
        self.stack.retain(|(convert_target_elements, _, _)| {
            !Self::is_unreachable(convert_target_elements, target)
        });
    }

    /// `setUnreachablePath` の `removeAll` の条件
    fn is_unreachable(
        convert_target_elements: &[ConvertTargetElement],
        target: &[Character],
    ) -> bool {
        let mut matched = 0;

        for item in convert_target_elements {
            // Determine how many characters of `item.string` are stable
            let s = &item.string;
            let mut stable_count = s.len();
            match &item.input_style {
                InputStyle::Direct => {}
                InputStyle::Roman2Kana | InputStyle::Mapped(_) => {
                    // Use cached table when available to avoid repeated lookups
                    let table: std::sync::Arc<InputTable> = if let Some(cached) = &item.cached_table
                    {
                        std::sync::Arc::clone(cached)
                    } else if let InputStyle::Mapped(id) = &item.input_style {
                        InputStyleManager::shared().table(id)
                    } else {
                        InputStyleManager::shared().table(&InputTableID::DefaultRomanToKana)
                    };
                    if !s.is_empty() && table.max_unstable_suffix_length() > 0 {
                        let max_len = table.max_unstable_suffix_length().min(s.len());
                        // Find the longest unstable suffix; subtract its length
                        let mut remove = 0;
                        let mut idx = max_len;
                        while idx >= 1 {
                            // Construct a tiny suffix array for set membership; lengths are small
                            let tail: Vec<Character> = sub(s, s.len() - idx..s.len()).to_vec();
                            if table.unstable_suffixes().contains(&tail) {
                                remove = idx;
                                break;
                            }
                            idx -= 1;
                        }
                        stable_count -= remove;
                    }
                }
            }

            if stable_count > 0 {
                // Compare only up to remaining target length and stable chars
                let need = stable_count.min(target.len() - matched);
                if need > 0 {
                    // Fast element-wise compare; bail on first mismatch
                    for i in 0..need {
                        if at_ref(s, i) != at_ref(target, matched + i) {
                            // Mismatch before covering target → keep (reachable)
                            return false;
                        }
                    }
                    matched += need;
                    if matched >= target.len() {
                        // Stable part fully covers target prefix → unreachable → remove
                        return true;
                    }
                }
            }

            // If we encountered an unstable tail (stableCount < s.count), we stop extending here.
            if stable_count < s.len() {
                break;
            }
        }
        // Did not fully match target with stable prefix → keep
        false
    }

    /// `next()`
    pub fn next_item(&mut self) -> Option<TypoGeneratorItem> {
        while let Some((convert_target_elements, count, penalty)) = self.stack.pop() {
            let mut result: Option<TypoGeneratorItem> = None;
            if self
                .range
                .right_index_range
                .contains(&(count + self.range.left_index - 1))
            {
                let original_convert_target: Vec<Character> = convert_target_elements
                    .iter()
                    .flat_map(|element| element.string.iter().map(Character::to_katakana))
                    .collect();
                if self.range.left_index + count < self.inputs.len() {
                    let mut new_convert_target_elements = convert_target_elements.clone();
                    ComposingText::update_convert_target_elements(
                        &mut new_convert_target_elements,
                        at_ref(&self.inputs, self.range.left_index + count),
                    );
                    if Self::check(&convert_target_elements, &new_convert_target_elements) {
                        result = Some((
                            original_convert_target,
                            (
                                LatticeIndex::Input(count + self.range.left_index - 1),
                                penalty,
                            ),
                        ));
                    }
                } else {
                    result = Some((
                        original_convert_target,
                        (
                            LatticeIndex::Input(count + self.range.left_index - 1),
                            penalty,
                        ),
                    ));
                }
            }
            // エスケープ
            if self.nodes.len() <= count {
                if let Some(result) = result {
                    return Some(result);
                }
                continue;
            }
            // 訂正数上限(3個)
            if penalty >= self.max_penalty {
                let element = at_ref(&self.inputs, self.range.left_index + count);
                let correct = match &element.piece {
                    InputPiece::Character(c) => InputElement::new(
                        InputPiece::Character(c.to_katakana()),
                        element.input_style.clone(),
                    ),
                    InputPiece::Key {
                        intention, input, ..
                    } => InputElement::new(
                        InputPiece::Character(intention.as_ref().unwrap_or(input).to_katakana()),
                        element.input_style.clone(),
                    ),
                    InputPiece::CompositionSeparator => element.clone(),
                };
                // +1 for `correct`
                if count + 1 > self.nodes.len() {
                    if let Some(result) = result {
                        return Some(result);
                    }
                    continue;
                }
                let mut convert_target_elements = convert_target_elements;
                ComposingText::update_convert_target_elements(
                    &mut convert_target_elements,
                    &correct,
                );
                self.stack
                    .push((convert_target_elements, count + 1, penalty));
            } else {
                // ノード数は高々1, 2なので、for loopを回す方が効率が良い
                let nodes = at_ref(&self.nodes, count);
                for node in nodes {
                    if count + node.input_elements.len() > self.nodes.len() {
                        continue;
                    }
                    let mut convert_target_elements = convert_target_elements.clone();
                    for element in &node.input_elements {
                        ComposingText::update_convert_target_elements(
                            &mut convert_target_elements,
                            element,
                        );
                    }
                    self.stack.push((
                        convert_target_elements,
                        count + node.input_elements.len(),
                        penalty + node.weight,
                    ));
                }
            }
            // このループで出力すべきものがある場合は出力する（yield）
            if let Some(result) = result {
                return Some(result);
            }
        }
        None
    }

    /// `getTypo(_:)`
    fn get_typo(elements: &[InputElement]) -> Vec<TypoCandidate> {
        if elements.is_empty() {
            return Vec::new();
        }
        let key = || -> String {
            let mut key = String::new();
            for element in elements {
                match &element.piece {
                    InputPiece::Character(c) => key.push_str(c.to_katakana().as_str()),
                    InputPiece::Key {
                        intention, input, ..
                    } => key.push_str(intention.as_ref().unwrap_or(input).to_katakana().as_str()),
                    InputPiece::CompositionSeparator => {}
                }
            }
            key
        };

        #[derive(Clone, Copy, PartialEq)]
        enum InputStylesType {
            None,
            OnlyDirect,
            OnlyRoman2KanaCompatible,
            Other,
        }
        let is_roman2kana_compatible = |style: &InputStyle| {
            matches!(
                style,
                InputStyle::Roman2Kana | InputStyle::Mapped(InputTableID::DefaultRomanToKana)
            )
        };
        let input_styles_type = elements
            .iter()
            .fold(InputStylesType::None, |result, element| match result {
                InputStylesType::Other => InputStylesType::Other,
                InputStylesType::OnlyDirect => {
                    if element.input_style == InputStyle::Direct {
                        InputStylesType::OnlyDirect
                    } else {
                        InputStylesType::Other
                    }
                }
                InputStylesType::OnlyRoman2KanaCompatible => {
                    if is_roman2kana_compatible(&element.input_style) {
                        InputStylesType::OnlyRoman2KanaCompatible
                    } else {
                        InputStylesType::Other
                    }
                }
                InputStylesType::None => {
                    if element.input_style == InputStyle::Direct {
                        InputStylesType::OnlyDirect
                    } else if is_roman2kana_compatible(&element.input_style) {
                        InputStylesType::OnlyRoman2KanaCompatible
                    } else {
                        InputStylesType::Other
                    }
                }
            });
        match input_styles_type {
            InputStylesType::OnlyDirect => {
                let key = key();
                let mut result = Self::lookup(Self::direct_possible_typo(), &key);
                if characters(&key).len() == 1 {
                    // そのまま
                    result.push(TypoCandidate {
                        input_elements: characters(&key)
                            .into_iter()
                            .map(|c| InputElement::from_character(c, InputStyle::Direct))
                            .collect(),
                        weight: 0.0,
                    });
                }
                result
            }
            InputStylesType::OnlyRoman2KanaCompatible => {
                let key = key();
                let mut result = Self::lookup(Self::roman2kana_possible_typo(), &key);
                if characters(&key).len() == 1 {
                    // そのまま
                    result.push(TypoCandidate {
                        input_elements: characters(&key)
                            .into_iter()
                            .map(|c| InputElement::from_character(c, InputStyle::Roman2Kana))
                            .collect(),
                        weight: 0.0,
                    });
                }
                result
            }
            InputStylesType::None | InputStylesType::Other => {
                // `.mapped`や、混ざっているケースでここに到達する
                if elements.len() == 1 {
                    vec![TypoCandidate {
                        input_elements: elements.to_vec(),
                        weight: 0.0,
                    }]
                } else {
                    Vec::new()
                }
            }
        }
    }

    /// `dictionary[key, default: []]`（キーは `String` の `==` なので正規等価）
    fn lookup(dictionary: &HashMap<String, Vec<TypoCandidate>>, key: &str) -> Vec<TypoCandidate> {
        dictionary
            .get(nfc(key).as_ref())
            .cloned()
            .unwrap_or_default()
    }

    /// ダイレクト入力用
    fn direct_possible_typo() -> &'static HashMap<String, Vec<TypoCandidate>> {
        static TABLE: OnceLock<HashMap<String, Vec<TypoCandidate>>> = OnceLock::new();
        TABLE.get_or_init(|| {
            let units: [(&str, &[(&str, PValue)]); 28] = [
                ("カ", &[("ガ", 7.0)]),
                ("キ", &[("ギ", 3.5)]),
                ("ク", &[("グ", 3.5)]),
                ("ケ", &[("ゲ", 3.5)]),
                ("コ", &[("ゴ", 3.5)]),
                ("サ", &[("ザ", 3.5)]),
                ("シ", &[("ジ", 3.5)]),
                ("ス", &[("ズ", 3.5)]),
                ("セ", &[("ゼ", 3.5)]),
                ("ソ", &[("ゾ", 3.5)]),
                ("タ", &[("ダ", 6.0)]),
                ("チ", &[("ヂ", 3.5)]),
                ("ツ", &[("ッ", 6.0), ("ヅ", 4.5)]),
                ("テ", &[("デ", 6.0)]),
                ("ト", &[("ド", 4.5)]),
                ("ハ", &[("バ", 4.5), ("パ", 6.0)]),
                ("ヒ", &[("ビ", 3.5), ("ピ", 4.5)]),
                ("フ", &[("ブ", 3.5), ("プ", 4.5)]),
                ("ヘ", &[("ベ", 3.5), ("ペ", 4.5)]),
                ("ホ", &[("ボ", 3.5), ("ポ", 4.5)]),
                ("バ", &[("パ", 3.5)]),
                ("ビ", &[("ピ", 3.5)]),
                ("ブ", &[("プ", 3.5)]),
                ("ベ", &[("ペ", 3.5)]),
                ("ボ", &[("ポ", 3.5)]),
                ("ヤ", &[("ャ", 3.5)]),
                ("ユ", &[("ュ", 3.5)]),
                ("ヨ", &[("ョ", 3.5)]),
            ];
            units
                .iter()
                .map(|&(key, values)| (nfc(key).into_owned(), Self::direct_candidates(values)))
                .collect()
        })
    }

    fn direct_candidates(values: &[(&str, PValue)]) -> Vec<TypoCandidate> {
        values
            .iter()
            .map(|&(value, weight)| TypoCandidate {
                input_elements: characters(value)
                    .into_iter()
                    .map(|c| InputElement::new(InputPiece::Character(c), InputStyle::Direct))
                    .collect(),
                weight,
            })
            .collect()
    }

    fn roman2kana_possible_typo() -> &'static HashMap<String, Vec<TypoCandidate>> {
        static TABLE: OnceLock<HashMap<String, Vec<TypoCandidate>>> = OnceLock::new();
        TABLE.get_or_init(|| {
            [
                ("bs", "ba"),
                ("no", "bo"),
                ("li", "ki"),
                ("lo", "ko"),
                ("lu", "ku"),
                ("my", "mu"),
                ("tp", "to"),
                ("ts", "ta"),
                ("wi", "wo"),
                ("pu", "ou"),
            ]
            .iter()
            .map(|&(key, value)| {
                (
                    key.to_string(),
                    vec![TypoCandidate {
                        input_elements: characters(value)
                            .into_iter()
                            .map(|c| {
                                InputElement::new(InputPiece::Character(c), InputStyle::Roman2Kana)
                            })
                            .collect(),
                        weight: 3.5,
                    }],
                )
            })
            .collect()
        })
    }
}
