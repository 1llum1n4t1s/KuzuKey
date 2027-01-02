use std::collections::HashMap;
use std::sync::Arc;

use swift_utils::{Character, character_count, characters, nfc};

use super::input_piece::InputPiece;
use super::input_style::InputStyle;
use super::input_style_manager::InputStyleManager;
use super::input_table::InputTable;
use super::input_table_id::InputTableID;

#[derive(Clone, Debug)]
pub enum ComposingCount {
    InputCount(isize),
    SurfaceCount(isize),
    Composite(Box<ComposingCount>, Box<ComposingCount>),
}

impl ComposingCount {
    #[must_use]
    pub fn composite(lhs: Self, rhs: Self) -> Self {
        match (&lhs, &rhs) {
            (Self::InputCount(l), Self::InputCount(r)) => Self::InputCount(l + r),
            (Self::SurfaceCount(l), Self::SurfaceCount(r)) => Self::SurfaceCount(l + r),
            _ => Self::Composite(Box::new(lhs), Box::new(rhs)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct InputElement {
    pub piece: InputPiece,
    pub input_style: InputStyle,
}

impl InputElement {
    #[must_use]
    pub fn new(piece: InputPiece, input_style: InputStyle) -> Self {
        Self { piece, input_style }
    }

    #[must_use]
    pub fn from_character(character: Character, input_style: InputStyle) -> Self {
        Self::new(InputPiece::Character(character), input_style)
    }

    fn frozen_separator() -> Self {
        Self::new(InputPiece::CompositionSeparator, InputStyle::frozen())
    }
}

#[derive(Clone, Debug)]
pub struct ConvertTargetElement {
    pub string: Vec<Character>,
    pub input_style: InputStyle,
    pub cached_table: Option<Arc<InputTable>>,
}

impl PartialEq for ConvertTargetElement {
    fn eq(&self, other: &Self) -> bool {
        self.input_style == other.input_style && self.string == other.string
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DifferenceSuffix {
    pub deleted_input: usize,
    pub added_input: usize,
    pub deleted_surface: usize,
    pub added_surface: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ComposingText {
    convert_target_cursor_position: isize,
    input: Vec<InputElement>,
    convert_target: String,
}

impl PartialEq for ComposingText {
    fn eq(&self, other: &Self) -> bool {
        self.convert_target_cursor_position == other.convert_target_cursor_position
            && self.input == other.input
            && nfc(&self.convert_target) == nfc(&other.convert_target)
    }
}

impl Eq for ComposingText {}

#[derive(Clone, Copy)]
struct IndexPair {
    input_index: usize,
    surface_index: isize,
}

#[expect(
    clippy::expect_used,
    reason = "INFALLIBLE: Swift は負の添字・個数で停止する。同じ条件で停止する"
)]
fn to_index(n: isize) -> usize {
    usize::try_from(n).expect("negative index")
}

fn count_of(s: &str) -> isize {
    isize::try_from(character_count(s)).unwrap_or(isize::MAX)
}

fn join(chars: &[Character]) -> String {
    chars.iter().map(Character::as_str).collect()
}

fn prefix_chars(chars: &[Character], n: isize) -> &[Character] {
    let n = to_index(n).min(chars.len());
    chars.get(..n).unwrap_or_default()
}

#[expect(
    clippy::expect_used,
    reason = "INFALLIBLE: Swift の `Array(convertTarget)[a..<b]` は範囲外で停止する。同じ条件で停止する"
)]
fn chars_range(chars: &[Character], start: isize, end: isize) -> &[Character] {
    chars
        .get(to_index(start)..to_index(end))
        .expect("range out of bounds")
}

fn table_for(style: &InputStyle) -> Option<Arc<InputTable>> {
    match style {
        InputStyle::Direct => None,
        InputStyle::Roman2Kana => {
            Some(InputStyleManager::shared().table(&InputTableID::DefaultRomanToKana))
        }
        InputStyle::Mapped(id) => Some(InputStyleManager::shared().table(id)),
    }
}

impl ComposingText {
    #[must_use]
    pub fn new(
        convert_target_cursor_position: isize,
        input: Vec<InputElement>,
        convert_target: String,
    ) -> Self {
        Self {
            convert_target_cursor_position,
            input,
            convert_target,
        }
    }

    #[must_use]
    pub fn convert_target_cursor_position(&self) -> isize {
        self.convert_target_cursor_position
    }

    #[must_use]
    pub fn input(&self) -> &[InputElement] {
        &self.input
    }

    #[must_use]
    pub fn convert_target(&self) -> &str {
        &self.convert_target
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.convert_target.is_empty()
    }

    #[must_use]
    pub fn is_at_end_index(&self) -> bool {
        count_of(&self.convert_target) == self.convert_target_cursor_position
    }

    #[must_use]
    pub fn is_at_start_index(&self) -> bool {
        self.convert_target_cursor_position == 0
    }

    #[must_use]
    pub fn convert_target_before_cursor(&self) -> String {
        join(prefix_chars(
            &characters(&self.convert_target),
            self.convert_target_cursor_position,
        ))
    }

    fn get_independent_segment_boundaries(&self) -> Vec<IndexPair> {
        let mut boundaries = vec![IndexPair {
            input_index: 0,
            surface_index: 0,
        }];
        let mut converting: Vec<ConvertTargetElement> = Vec::new();
        let mut converted_length: isize = 0;

        for (current_input_index, element) in self.input.iter().enumerate() {
            let previous_element_count = converting.len();
            let previous_tail_count = converting.last().map_or(0, |e| e.string.len());
            let deleted_count = Self::update_convert_target_elements(&mut converting, element);

            let previous_converted_length = converted_length;
            let current_tail_count = converting.last().map_or(0, |e| e.string.len());
            if converting.len() == previous_element_count {
                converted_length += current_tail_count as isize - previous_tail_count as isize;
            } else {
                converted_length += current_tail_count as isize;
            }

            while let Some(last) = boundaries.pop() {
                if last.surface_index <= previous_converted_length - deleted_count as isize {
                    boundaries.push(last);
                    break;
                }
            }
            boundaries.push(IndexPair {
                input_index: current_input_index + 1,
                surface_index: converted_length,
            });
        }
        boundaries
    }

    fn force_get_input_cursor_position(&mut self, target_surface_index: isize) -> usize {
        let surface_len = count_of(&self.convert_target);
        if target_surface_index <= 0 {
            return 0;
        } else if target_surface_index >= surface_len {
            return self.input.len();
        }

        let mut boundaries = self.get_independent_segment_boundaries();
        let mut cursor_segment_end = IndexPair {
            input_index: self.input.len(),
            surface_index: surface_len,
        };
        let mut cursor_segment_start = IndexPair {
            input_index: 0,
            surface_index: 0,
        };

        while let Some(independent_start) = boundaries.pop() {
            if independent_start.surface_index == target_surface_index {
                return independent_start.input_index;
            } else if independent_start.surface_index < target_surface_index {
                cursor_segment_start = independent_start;
                break;
            }
            if independent_start.surface_index < cursor_segment_end.surface_index {
                cursor_segment_end = independent_start;
            }
        }

        let all_chars = characters(&self.convert_target);
        let frozen_elements: Vec<InputElement> = chars_range(
            &all_chars,
            cursor_segment_start.surface_index,
            cursor_segment_end.surface_index,
        )
        .iter()
        .map(|c| InputElement::from_character(c.clone(), InputStyle::frozen()))
        .collect();
        self.input.splice(
            cursor_segment_start.input_index..cursor_segment_end.input_index,
            frozen_elements,
        );

        to_index(
            target_surface_index - cursor_segment_start.surface_index
                + cursor_segment_start.input_index as isize,
        )
    }

    fn diff(old: &[Character], new: &str) -> (isize, String) {
        let new_chars = characters(new);
        let common = old
            .iter()
            .zip(new_chars.iter())
            .take_while(|(a, b)| a == b)
            .count();
        let delete = old.len() as isize - common as isize;
        (delete, join(new_chars.get(common..).unwrap_or_default()))
    }

    pub fn insert_str_at_cursor_position(&mut self, string: &str, input_style: &InputStyle) {
        self.insert_at_cursor_position(
            characters(string)
                .into_iter()
                .map(|c| InputElement::from_character(c, input_style.clone()))
                .collect(),
        );
    }

    pub fn insert_at_cursor_position(&mut self, mut elements: Vec<InputElement>) {
        if elements.is_empty() {
            return;
        }
        let mut input_cursor_position =
            self.force_get_input_cursor_position(self.convert_target_cursor_position);
        if !self.is_at_end_index() {
            elements.push(InputElement::frozen_separator());
        }
        if let Some(left_input_index) = input_cursor_position.checked_sub(1)
            && let Some(left_element) = self.input.get(left_input_index)
            && left_element.piece == InputPiece::CompositionSeparator
            && left_element.input_style == InputStyle::frozen()
        {
            self.input.remove(left_input_index);
            input_cursor_position = left_input_index;
        }
        let inserted = elements.len();
        self.input
            .splice(input_cursor_position..input_cursor_position, elements);

        let all_chars = characters(&self.convert_target);
        let old_convert_target = prefix_chars(&all_chars, self.convert_target_cursor_position);
        let new_convert_target =
            Self::get_convert_target(self.input.iter().take(input_cursor_position + inserted));
        let (delete, input) = Self::diff(old_convert_target, &new_convert_target);
        let remaining = all_chars
            .get(to_index(self.convert_target_cursor_position)..)
            .map(join)
            .unwrap_or_default();
        self.convert_target = format!("{new_convert_target}{remaining}");
        self.convert_target_cursor_position -= delete;
        self.convert_target_cursor_position += count_of(&input);
    }

    pub fn delete_forward_from_cursor_position(&mut self, count: isize) {
        let count =
            (count_of(&self.convert_target) - self.convert_target_cursor_position).min(count);
        if count == 0 {
            return;
        }
        self.convert_target_cursor_position += count;
        self.delete_backward_from_cursor_position(count);
    }

    pub fn delete_backward_from_cursor_position(&mut self, count: isize) {
        let count = self.convert_target_cursor_position.min(count);

        if count == 0 {
            return;
        }
        let mut target_cursor_position =
            self.force_get_input_cursor_position(self.convert_target_cursor_position - count);
        let mut input_cursor_position =
            self.force_get_input_cursor_position(self.convert_target_cursor_position);

        if let Some(target_cursor_position_left) = target_cursor_position.checked_sub(1)
            && let Some(left_element) = self.input.get(target_cursor_position_left)
            && left_element.piece == InputPiece::CompositionSeparator
            && left_element.input_style == InputStyle::frozen()
        {
            self.input.remove(target_cursor_position_left);
            target_cursor_position = target_cursor_position_left;
            input_cursor_position -= 1;
        }
        if target_cursor_position == 0 || input_cursor_position == self.input.len() {
            self.input
                .drain(target_cursor_position..input_cursor_position);
        } else {
            self.input.splice(
                target_cursor_position..input_cursor_position,
                [InputElement::frozen_separator()],
            );
        }
        self.convert_target_cursor_position -= count;

        self.convert_target = Self::get_convert_target(self.input.iter());
    }

    pub fn move_cursor_from_cursor_position(&mut self, count: isize) -> isize {
        let count = (count_of(&self.convert_target) - self.convert_target_cursor_position)
            .min(count)
            .max(-self.convert_target_cursor_position);
        self.convert_target_cursor_position += count;
        count
    }

    pub fn prefix_complete(&mut self, composing_count: &ComposingCount) {
        match composing_count {
            ComposingCount::InputCount(corresponding_count) => {
                let corresponding_count = (*corresponding_count).min(self.input.len() as isize);
                self.input.drain(..to_index(corresponding_count));
                let new_convert_target = Self::get_convert_target(self.input.iter());
                let cursor_delta = count_of(&self.convert_target) - count_of(&new_convert_target);
                self.convert_target = new_convert_target;
                self.convert_target_cursor_position -= cursor_delta;
                if self.convert_target_cursor_position == 0 {
                    self.convert_target_cursor_position = count_of(&self.convert_target);
                }
            }
            ComposingCount::SurfaceCount(corresponding_count) => {
                let index = self.force_get_input_cursor_position(*corresponding_count);
                self.input.drain(..index);
                let chars = characters(&self.convert_target);
                self.convert_target = chars
                    .get(to_index(*corresponding_count).min(chars.len())..)
                    .map(join)
                    .unwrap_or_default();
                self.convert_target_cursor_position -= *corresponding_count;
                if self.convert_target_cursor_position == 0 {
                    self.convert_target_cursor_position = count_of(&self.convert_target);
                }
            }
            ComposingCount::Composite(left, right) => {
                self.prefix_complete(left);
                self.prefix_complete(right);
            }
        }
    }

    #[must_use]
    pub fn prefix_to_cursor_position(&self) -> Self {
        let mut text = self.clone();
        let index = text.force_get_input_cursor_position(text.convert_target_cursor_position);
        text.input.truncate(index);
        text.convert_target = join(prefix_chars(
            &characters(&text.convert_target),
            text.convert_target_cursor_position,
        ));
        text
    }

    #[must_use]
    pub fn input_index_to_surface_index_map(&self) -> HashMap<usize, usize> {
        if self.has_identity_input_surface_index_mapping() {
            return (0..=self.input.len()).map(|i| (i, i)).collect();
        }
        self.get_independent_segment_boundaries()
            .into_iter()
            .map(|b| (b.input_index, to_index(b.surface_index)))
            .collect()
    }

    #[must_use]
    pub fn has_identity_input_surface_index_mapping(&self) -> bool {
        self.input.len() as isize == count_of(&self.convert_target)
            && self.input.iter().all(|e| {
                e.input_style == InputStyle::Direct && matches!(e.piece, InputPiece::Character(_))
            })
    }

    pub fn stop_composition(&mut self) {
        self.input = Vec::new();
        self.convert_target = String::new();
        self.convert_target_cursor_position = 0;
    }
}

impl ComposingText {
    pub fn get_convert_target<'a>(elements: impl IntoIterator<Item = &'a InputElement>) -> String {
        let mut convert_target_elements: Vec<ConvertTargetElement> = Vec::new();
        for element in elements {
            Self::update_convert_target_elements(&mut convert_target_elements, element);
        }
        convert_target_elements
            .iter()
            .map(|e| join(&e.string))
            .collect()
    }

    pub fn update_convert_target_elements(
        current_elements: &mut Vec<ConvertTargetElement>,
        new_element: &InputElement,
    ) -> usize {
        if current_elements.is_empty() {
            if new_element.piece == InputPiece::CompositionSeparator {
                return 0;
            }
            let table = table_for(&new_element.input_style);
            let s = Self::initialize_convert_target(table.as_deref(), &new_element.piece);
            current_elements.push(ConvertTargetElement {
                string: s,
                input_style: new_element.input_style.clone(),
                cached_table: table,
            });
            return 0;
        }
        if let Some(last) = current_elements.last_mut()
            && last.input_style == new_element.input_style
        {
            let table = last.cached_table.clone();
            return Self::update_convert_target(
                &mut last.string,
                table.as_deref(),
                &new_element.piece,
            );
        }
        let table = table_for(&new_element.input_style);
        let s = Self::initialize_convert_target(table.as_deref(), &new_element.piece);
        current_elements.push(ConvertTargetElement {
            string: s,
            input_style: new_element.input_style.clone(),
            cached_table: table,
        });
        0
    }

    #[must_use]
    pub fn initialize_convert_target(
        cached_table: Option<&InputTable>,
        initial_piece: &InputPiece,
    ) -> Vec<Character> {
        if let Some(table) = cached_table {
            let mut buf: Vec<Character> = Vec::new();
            table.apply(&mut buf, initial_piece);
            buf
        } else {
            match initial_piece {
                InputPiece::Character(character) => vec![character.clone()],
                InputPiece::CompositionSeparator => Vec::new(),
                InputPiece::Key {
                    intention, input, ..
                } => vec![intention.clone().unwrap_or_else(|| input.clone())],
            }
        }
    }

    pub fn update_convert_target(
        convert_target: &mut Vec<Character>,
        cached_table: Option<&InputTable>,
        piece: &InputPiece,
    ) -> usize {
        match piece {
            InputPiece::Character(ch) => {
                if let Some(table) = cached_table {
                    table.apply(convert_target, piece)
                } else {
                    convert_target.push(ch.clone());
                    0
                }
            }
            InputPiece::Key {
                intention, input, ..
            } => {
                if let Some(table) = cached_table {
                    table.apply(convert_target, piece)
                } else {
                    convert_target.push(intention.clone().unwrap_or_else(|| input.clone()));
                    0
                }
            }
            InputPiece::CompositionSeparator => {
                cached_table.map_or(0, |table| table.apply(convert_target, piece))
            }
        }
    }
}

impl ComposingText {
    #[must_use]
    pub fn difference_suffix(&self, previous_data: &Self) -> DifferenceSuffix {
        let common = self
            .input
            .iter()
            .zip(previous_data.input.iter())
            .take_while(|(a, b)| a == b)
            .count();
        let deleted = previous_data.input.len() - common;
        let added = self.input.len() - common;

        let self_chars = characters(&self.convert_target);
        let previous_chars = characters(&previous_data.convert_target);
        let common_surface = self_chars
            .iter()
            .zip(previous_chars.iter())
            .take_while(|(a, b)| a == b)
            .count();
        DifferenceSuffix {
            deleted_input: deleted,
            added_input: added,
            deleted_surface: previous_chars.len() - common_surface,
            added_surface: self_chars.len() - common_surface,
        }
    }

    #[must_use]
    pub fn input_has_suffix(&self, suffix: &Self) -> bool {
        self.input.ends_with(&suffix.input)
    }
}
