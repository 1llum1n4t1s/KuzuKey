//! `InputManagement/InputTables/`: 既定の入力方式（ローマ字・AZIK・JIS かな・US かな）の表。
//!
//! 表のデータは元のソースと同じ内容・順序（`data.rs`）。
//! `InputPiece`・`KeyElement`・`ValueElement`・`InputTableMap` は `InputManagement/` の別ファイルへ移した。
//! wave 0 のコードとテストが `input_tables::` から参照しているので、ここから再公開する。

use std::collections::BTreeSet;
use std::sync::OnceLock;

use swift_utils::{Character, characters};

pub use super::input_piece::{InputPiece, Modifier};
pub use super::input_table::{DuplicateKeyError, InputTableMap, KeyElement, ValueElement};

mod data;

/// `InputTables.Helper.constructPieceMap`
///
/// `base` の文字列キーは 1 文字（書記素クラスタ）ごとの `.piece(.character(_))` の列に、値は `.character(_)` の列にする。
///
/// # Errors
/// `base` の中で（正規等価も含めて）同じキーが 2 度出てきたとき。
pub fn construct_piece_map(
    base: &[(&str, &str)],
    additional_mapping: Vec<(Vec<KeyElement>, Vec<ValueElement>)>,
) -> Result<InputTableMap, DuplicateKeyError> {
    let mut map = InputTableMap::from_unique_pairs(base.iter().map(|(key, value)| {
        (
            characters(key)
                .into_iter()
                .map(|c| KeyElement::Piece(InputPiece::Character(c)))
                .collect(),
            characters(value)
                .into_iter()
                .map(ValueElement::Character)
                .collect(),
        )
    }))?;
    map.merge_keeping_first(additional_mapping);
    Ok(map)
}

fn piece_character(s: &str) -> KeyElement {
    // 呼び出しはすべて 1 文字のリテラルなので、`Character::new` は失敗しない。
    KeyElement::Piece(InputPiece::Character(character(s)))
}

#[expect(
    clippy::expect_used,
    reason = "呼び出しはすべて 1 文字のリテラルで、Swift の Character(\"x\") と同じく失敗しない"
)]
fn character(s: &str) -> Character {
    Character::new(s).expect("single grapheme literal")
}

fn separator() -> KeyElement {
    KeyElement::Piece(InputPiece::CompositionSeparator)
}

#[expect(
    clippy::expect_used,
    reason = "固定の表にキーの重複は無い（Swift は重複すると停止するので、元も失敗しない。tests で確かめる）"
)]
fn build(
    base: &[(&str, &str)],
    additional_mapping: Vec<(Vec<KeyElement>, Vec<ValueElement>)>,
) -> InputTableMap {
    construct_piece_map(base, additional_mapping)
        .expect("built-in input table has no duplicate keys")
}

/// 元の `defaultAzik` の表（キーと値の文字列の対。元の順序）。
#[must_use]
pub fn default_azik_map() -> &'static [(&'static str, &'static str)] {
    &data::DEFAULT_AZIK
}

/// 元の `defaultKanaJIS` の表（キーと値の文字列の対。元の順序）。
#[must_use]
pub fn default_kana_jis_map() -> &'static [(&'static str, &'static str)] {
    &data::DEFAULT_KANA_JIS
}

/// 元の `defaultKanaUS` の表（キーと値の文字列の対。元の順序）。
#[must_use]
pub fn default_kana_us_map() -> &'static [(&'static str, &'static str)] {
    &data::DEFAULT_KANA_US
}

/// 元の `defaultRomanToKanaMap`（private）の中身。入力は文字列の対のまま。
#[must_use]
pub fn default_roman_to_kana_map() -> &'static [(&'static str, &'static str)] {
    &data::DEFAULT_ROMAN_TO_KANA
}

/// `InputTables.defaultRomanToKanaPieceMap`（末尾の規則を含む）
#[must_use]
pub fn default_roman_to_kana_piece_map() -> &'static InputTableMap {
    static MAP: OnceLock<InputTableMap> = OnceLock::new();
    MAP.get_or_init(|| {
        build(
            &data::DEFAULT_ROMAN_TO_KANA,
            vec![
                (vec![separator()], vec![]),
                (
                    vec![piece_character("n"), separator()],
                    vec![ValueElement::Character(character("ん"))],
                ),
                (
                    vec![piece_character("n"), KeyElement::Any1],
                    vec![ValueElement::Character(character("ん")), ValueElement::Any1],
                ),
            ],
        )
    })
}

/// `InputTables.defaultAzikPieceMap`
#[must_use]
pub fn default_azik_piece_map() -> &'static InputTableMap {
    static MAP: OnceLock<InputTableMap> = OnceLock::new();
    MAP.get_or_init(|| build(&data::DEFAULT_AZIK, vec![(vec![separator()], vec![])]))
}

/// `InputTables.defaultKanaJISPieceMap`
#[must_use]
pub fn default_kana_jis_piece_map() -> &'static InputTableMap {
    static MAP: OnceLock<InputTableMap> = OnceLock::new();
    MAP.get_or_init(|| {
        build(
            &data::DEFAULT_KANA_JIS,
            vec![
                (vec![separator()], vec![]),
                (
                    vec![KeyElement::Piece(InputPiece::Key {
                        intention: Some(character("0")),
                        input: character("0"),
                        modifiers: BTreeSet::from([Modifier::Shift]),
                    })],
                    vec![ValueElement::Character(character("を"))],
                ),
            ],
        )
    })
}

/// `InputTables.defaultKanaUSPieceMap`
#[must_use]
pub fn default_kana_us_piece_map() -> &'static InputTableMap {
    static MAP: OnceLock<InputTableMap> = OnceLock::new();
    MAP.get_or_init(|| build(&data::DEFAULT_KANA_US, vec![(vec![separator()], vec![])]))
}
