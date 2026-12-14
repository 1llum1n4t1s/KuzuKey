//! `InputManagement/ComposingText.swift`
//!
//! ユーザ入力、変換対象文字列、ディスプレイされる文字列、の3つを同時にハンドルするための構造体。
//!
//! Swift の `Int` の位置・個数は `isize`、添字は `usize` で持つ。Swift が停止（trap）する所
//! （負の添字・範囲外）は panic にする。`convertTarget` は元と同じく `String` で持ち、
//! 数えるたびに書記素へ分け直す（連結で結合文字がくっつく挙動を揃えるため）。

use std::collections::HashMap;
use std::sync::Arc;

use swift_utils::{Character, character_count, characters, nfc};

use super::input_piece::InputPiece;
use super::input_style::InputStyle;
use super::input_style_manager::InputStyleManager;
use super::input_table::InputTable;
use super::input_table_id::InputTableID;

/// `ComposingCount`
///
/// 元は `ConverterAPI/Candidate.swift` にある。`prefixComplete` が使う最小限（ケースと `composite(_:_:)`）を
/// 仮置きした。ConverterAPI を移すときにそちらへ移し、`Equatable`（`flatten` による比較）もそこで足す。
#[derive(Clone, Debug)]
pub enum ComposingCount {
    /// composingText.input において対応する文字数。
    InputCount(isize),
    /// composingText.convertTarget において対応する文字数。
    SurfaceCount(isize),
    /// 複数のカウントの連結
    Composite(Box<ComposingCount>, Box<ComposingCount>),
}

impl ComposingCount {
    /// `static func composite(_:_:)`: 同じ種類が並ぶときは足し合わせる。
    #[must_use]
    pub fn composite(lhs: Self, rhs: Self) -> Self {
        match (&lhs, &rhs) {
            (Self::InputCount(l), Self::InputCount(r)) => Self::InputCount(l + r),
            (Self::SurfaceCount(l), Self::SurfaceCount(r)) => Self::SurfaceCount(l + r),
            _ => Self::Composite(Box::new(lhs), Box::new(rhs)),
        }
    }
}

/// `ComposingText.InputElement`: ユーザ入力の単位
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct InputElement {
    /// 入力された要素
    pub piece: InputPiece,
    /// そのときの入力方式(ローマ字入力 / ダイレクト入力)
    pub input_style: InputStyle,
}

impl InputElement {
    #[must_use]
    pub fn new(piece: InputPiece, input_style: InputStyle) -> Self {
        Self { piece, input_style }
    }

    /// `init(character:inputStyle:)`
    #[must_use]
    pub fn from_character(character: Character, input_style: InputStyle) -> Self {
        Self::new(InputPiece::Character(character), input_style)
    }

    fn frozen_separator() -> Self {
        Self::new(InputPiece::CompositionSeparator, InputStyle::frozen())
    }
}

/// `ComposingText.ConvertTargetElement`: inputStyle が同一であるような文字列を集積したもの。
#[derive(Clone, Debug)]
pub struct ConvertTargetElement {
    pub string: Vec<Character>,
    pub input_style: InputStyle,
    /// 非 direct の入力方式の表を引き直さないためのキャッシュ
    pub cached_table: Option<Arc<InputTable>>,
}

impl PartialEq for ConvertTargetElement {
    fn eq(&self, other: &Self) -> bool {
        self.input_style == other.input_style && self.string == other.string
    }
}

/// `differenceSuffix(to:)` の戻り値
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DifferenceSuffix {
    pub deleted_input: usize,
    pub added_input: usize,
    pub deleted_surface: usize,
    pub added_surface: usize,
}

/// `ComposingText`
#[derive(Clone, Debug, Default)]
pub struct ComposingText {
    /// カーソルの位置。0は左端（左から右に書く言語の場合）に対応する。
    convert_target_cursor_position: isize,
    /// ユーザの入力シーケンス。
    input: Vec<InputElement>,
    /// 変換対象文字列。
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

/// inputとsurfaceのインデックス対応関係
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
    // INFALLIBLE: 文字数が isize::MAX を超えることはない。
    isize::try_from(character_count(s)).unwrap_or(isize::MAX)
}

fn join(chars: &[Character]) -> String {
    chars.iter().map(Character::as_str).collect()
}

/// `string.prefix(n)`（`n` が文字数より大きければ全体。負は停止）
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
    /// `init(convertTargetCursorPosition:input:convertTarget:)`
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

    /// 変換対象文字列が存在するか否か
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.convert_target.is_empty()
    }

    /// カーソルが右端に存在するか
    #[must_use]
    pub fn is_at_end_index(&self) -> bool {
        count_of(&self.convert_target) == self.convert_target_cursor_position
    }

    /// カーソルが左端に存在するか
    #[must_use]
    pub fn is_at_start_index(&self) -> bool {
        self.convert_target_cursor_position == 0
    }

    /// カーソルより前の変換対象
    #[must_use]
    pub fn convert_target_before_cursor(&self) -> String {
        join(prefix_chars(
            &characters(&self.convert_target),
            self.convert_target_cursor_position,
        ))
    }

    /// 独立セグメントの境界にあたるインデックスのリストを作成し、返す。
    /// 独立セグメントとは、編集しても他の部分に影響を与えない部分。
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
            // 現在の文字を入力した際に関連(依存)した文字列の長さ
            let deleted_count = Self::update_convert_target_elements(&mut converting, element);

            let previous_converted_length = converted_length;
            let current_tail_count = converting.last().map_or(0, |e| e.string.len());
            if converting.len() == previous_element_count {
                converted_length += current_tail_count as isize - previous_tail_count as isize;
            } else {
                // 入力方式が変わり、新しい独立した末尾要素が追加された。
                converted_length += current_tail_count as isize;
            }

            // 今回の文字入力による変換が、前の暫定独立セグメントの文字を含むローマ字テーブルエントリによって
            // 行われた場合、入力は前のセグメントに依存しているので、前のセグメントとの境界を消す。
            while let Some(last) = boundaries.pop() {
                if last.surface_index <= previous_converted_length - deleted_count as isize {
                    // deletedCount以上前の文字には依存していないので一度消した境界を戻す
                    boundaries.push(last);
                    break;
                }
            }
            // 現在の終端をセグメント境界と仮定する
            boundaries.push(IndexPair {
                input_index: current_input_index + 1,
                surface_index: converted_length,
            });
        }
        boundaries
    }

    /// `targetSurfaceIndex` に対応する input の位置を無理やり作り出す関数。
    /// 例えば `input` が `[k, y, o, u]` で `targetSurfaceIndex` が `2` の場合、
    /// `input` を `[き, ょ, u]` と置き換えた上で、`き|` と考えて `1` を返す。
    fn force_get_input_cursor_position(&mut self, target_surface_index: isize) -> usize {
        let surface_len = count_of(&self.convert_target);
        if target_surface_index <= 0 {
            return 0;
        } else if target_surface_index >= surface_len {
            return self.input.len();
        }

        let mut boundaries = self.get_independent_segment_boundaries();
        // カーソルが含まれるセグメントの始点と終点
        let mut cursor_segment_end = IndexPair {
            input_index: self.input.len(),
            surface_index: surface_len,
        };
        let mut cursor_segment_start = IndexPair {
            input_index: 0,
            surface_index: 0,
        };

        // カーソルが含まれる独立セグメントを探す
        while let Some(independent_start) = boundaries.pop() {
            if independent_start.surface_index == target_surface_index {
                // カーソルが独立セグメントの間にあり置換処理が必要ないので inputIndex をそのまま返す
                return independent_start.input_index;
            } else if independent_start.surface_index < target_surface_index {
                cursor_segment_start = independent_start;
                break;
            }
            // セグメントの surface が空でない場合、現在のセグメントの開始は次に処理するセグメントの終端になる
            if independent_start.surface_index < cursor_segment_end.surface_index {
                cursor_segment_end = independent_start;
            }
        }

        // targetSurfaceIndex が含まれる独立セグメント全体をひらがなで置換する。
        // この結果として生じるひらがなの文字は、`frozen` で処理する。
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

        // targetSurfaceIndex に相当する input の位置を計算
        to_index(
            target_surface_index - cursor_segment_start.surface_index
                + cursor_segment_start.input_index as isize,
        )
    }

    /// `diff(from:to:)`: 共通の先頭を除いた、消す文字数と足す文字列。
    fn diff(old: &[Character], new: &str) -> (isize, String) {
        let new_chars = characters(new);
        // ここの共通接頭辞は Foundation の `commonPrefix(with:)`。書記素ごとに正規等価で比べる近似。
        let common = old
            .iter()
            .zip(new_chars.iter())
            .take_while(|(a, b)| a == b)
            .count();
        let delete = old.len() as isize - common as isize;
        (delete, join(new_chars.get(common..).unwrap_or_default()))
    }

    /// 現在のカーソル位置に文字を追加する関数
    pub fn insert_str_at_cursor_position(&mut self, string: &str, input_style: &InputStyle) {
        self.insert_at_cursor_position(
            characters(string)
                .into_iter()
                .map(|c| InputElement::from_character(c, input_style.clone()))
                .collect(),
        );
    }

    /// 現在のカーソル位置に文字を追加する関数
    pub fn insert_at_cursor_position(&mut self, mut elements: Vec<InputElement>) {
        if elements.is_empty() {
            return;
        }
        let mut input_cursor_position =
            self.force_get_input_cursor_position(self.convert_target_cursor_position);
        // カーソルが右端にない場合、右側に変換の影響が及ぶのを防ぐため elements 終端に frozen の compositionSeparator を足す
        if !self.is_at_end_index() {
            elements.push(InputElement::frozen_separator());
        }
        // すでに compositionSeparator が左にあるときは削除して inputCursorPosition を更新
        if let Some(left_input_index) = input_cursor_position.checked_sub(1)
            && let Some(left_element) = self.input.get(left_input_index)
            && left_element.piece == InputPiece::CompositionSeparator
            && left_element.input_style == InputStyle::frozen()
        {
            self.input.remove(left_input_index);
            input_cursor_position = left_input_index;
        }
        // input, convertTarget, convertTargetCursorPosition の3つを更新する
        let inserted = elements.len();
        self.input
            .splice(input_cursor_position..input_cursor_position, elements);

        let all_chars = characters(&self.convert_target);
        let old_convert_target = prefix_chars(&all_chars, self.convert_target_cursor_position);
        let new_convert_target =
            Self::get_convert_target(self.input.iter().take(input_cursor_position + inserted));
        let (delete, input) = Self::diff(old_convert_target, &new_convert_target);
        // convertTarget を更新
        let remaining = all_chars
            .get(to_index(self.convert_target_cursor_position)..)
            .map(join)
            .unwrap_or_default();
        self.convert_target = format!("{new_convert_target}{remaining}");
        // convertTargetCursorPosition を更新
        self.convert_target_cursor_position -= delete;
        self.convert_target_cursor_position += count_of(&input);
    }

    /// 現在のカーソル位置から（左から右に書く言語では）右側の文字を削除する関数
    pub fn delete_forward_from_cursor_position(&mut self, count: isize) {
        let count =
            (count_of(&self.convert_target) - self.convert_target_cursor_position).min(count);
        if count == 0 {
            return;
        }
        self.convert_target_cursor_position += count;
        self.delete_backward_from_cursor_position(count);
    }

    /// 現在のカーソル位置から（左から右に書く言語では）左側の文字を削除する関数。
    /// エッジケースとして、`sha: しゃ|` の状態で1文字消すような場合がある。この場合、
    /// `[s, h, a]` を `[し, ゃ]` に変換した上で「ゃ」を削除する。
    pub fn delete_backward_from_cursor_position(&mut self, count: isize) {
        let count = self.convert_target_cursor_position.min(count);

        if count == 0 {
            return;
        }
        // この2つの値はこの順で計算する。
        // これから行く位置
        let mut target_cursor_position =
            self.force_get_input_cursor_position(self.convert_target_cursor_position - count);
        // 現在の位置
        let mut input_cursor_position =
            self.force_get_input_cursor_position(self.convert_target_cursor_position);

        // compositionSeparator が左にあるときは削除して targetCursorPosition と inputCursorPosition を更新
        if let Some(target_cursor_position_left) = target_cursor_position.checked_sub(1)
            && let Some(left_element) = self.input.get(target_cursor_position_left)
            && left_element.piece == InputPiece::CompositionSeparator
            && left_element.input_style == InputStyle::frozen()
        {
            self.input.remove(target_cursor_position_left);
            target_cursor_position = target_cursor_position_left;
            input_cursor_position -= 1;
        }
        // input を更新する
        if target_cursor_position == 0 || input_cursor_position == self.input.len() {
            self.input
                .drain(target_cursor_position..input_cursor_position);
        } else {
            // 削除範囲が先頭または終端に位置しない場合、削除の結果新しい変換が起きないように
            // .frozen の compositionSeparator と置換する
            self.input.splice(
                target_cursor_position..input_cursor_position,
                [InputElement::frozen_separator()],
            );
        }
        // カーソルを更新する
        self.convert_target_cursor_position -= count;

        // convertTarget を更新する
        self.convert_target = Self::get_convert_target(self.input.iter());
    }

    /// 現在のカーソル位置からカーソルを動かす関数。実際に動かした文字数を返す。
    pub fn move_cursor_from_cursor_position(&mut self, count: isize) -> isize {
        let count = (count_of(&self.convert_target) - self.convert_target_cursor_position)
            .min(count)
            .max(-self.convert_target_cursor_position);
        self.convert_target_cursor_position += count;
        count
    }

    /// 文頭の方を確定させる関数
    pub fn prefix_complete(&mut self, composing_count: &ComposingCount) {
        match composing_count {
            ComposingCount::InputCount(corresponding_count) => {
                let corresponding_count = (*corresponding_count).min(self.input.len() as isize);
                self.input.drain(..to_index(corresponding_count));
                // convertTarget を更新する
                let new_convert_target = Self::get_convert_target(self.input.iter());
                // カーソルの位置は、消す文字数の分削除する
                let cursor_delta = count_of(&self.convert_target) - count_of(&new_convert_target);
                self.convert_target = new_convert_target;
                self.convert_target_cursor_position -= cursor_delta;
                // もしも左端にカーソルが位置していたら、文頭に移動させる
                if self.convert_target_cursor_position == 0 {
                    self.convert_target_cursor_position = count_of(&self.convert_target);
                }
            }
            ComposingCount::SurfaceCount(corresponding_count) => {
                // 先頭 correspondingCount を削除する操作に相当する。カーソルを移動する
                let index = self.force_get_input_cursor_position(*corresponding_count);
                self.input.drain(..index);
                let chars = characters(&self.convert_target);
                self.convert_target = chars
                    .get(to_index(*corresponding_count).min(chars.len())..)
                    .map(join)
                    .unwrap_or_default();
                self.convert_target_cursor_position -= *corresponding_count;
                // もしも左端にカーソルが位置していたら、文頭に移動させる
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

    /// 現在のカーソル位置までの文字で `ComposingText` を作成し、返す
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

    /// input の位置から convertTarget の位置への対応。
    #[must_use]
    pub fn input_index_to_surface_index_map(&self) -> HashMap<usize, usize> {
        if self.has_identity_input_surface_index_mapping() {
            return (0..=self.input.len()).map(|i| (i, i)).collect();
        }
        // 同じ input の位置が複数あるときは後のものを採る。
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

// MARK: 部分領域の計算のためのAPI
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

    /// 戻り値は deletedCount。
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

    /// 戻り値は deletedCount。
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

// MARK: 差分計算用のAPI
impl ComposingText {
    /// 2つの `ComposingText` のデータを比較し、差分を計算する。
    /// `convertTarget` との整合性をとるため、`convertTarget` に合わせた上で比較する。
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
