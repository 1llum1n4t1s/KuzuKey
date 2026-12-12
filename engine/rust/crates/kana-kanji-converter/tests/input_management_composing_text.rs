//! `Tests/KanaKanjiConverterModuleTests/InputManagement/ComposingTextTests.swift`
//!
//! 期待値は元のまま。Swift の `Dictionary` リテラルは、書いた順のペアの列で渡す。

use std::error::Error;

use kana_kanji_converter::input_management::{
    ComposingCount, ComposingText, InputElement, InputPiece, InputStyle, InputStyleManager,
    InputTable, InputTableID, KeyElement, ValueElement,
};
use swift_utils::{Character, characters};

type TestResult = Result<(), Box<dyn Error>>;

#[expect(
    clippy::expect_used,
    reason = "テストのリテラルは必ず 1 文字（Swift の Character(\"x\") と同じ）"
)]
fn ch(s: &str) -> Character {
    Character::new(s).expect("single grapheme literal")
}

fn kp(s: &str) -> KeyElement {
    KeyElement::Piece(InputPiece::Character(ch(s)))
}

fn vc(s: &str) -> ValueElement {
    ValueElement::Character(ch(s))
}

/// `ComposingText.InputElement(character:inputStyle:)`
fn el(s: &str, style: &InputStyle) -> InputElement {
    InputElement::from_character(ch(s), style.clone())
}

fn cs(style: &InputStyle) -> InputElement {
    InputElement::new(InputPiece::CompositionSeparator, style.clone())
}

fn frozen() -> InputStyle {
    InputStyle::frozen()
}

fn mapped(name: &str) -> InputStyle {
    InputStyle::Mapped(InputTableID::TableName(name.to_owned()))
}

fn sequential_input(c: &mut ComposingText, sequence: &str, input_style: &InputStyle) {
    for character in characters(sequence) {
        c.insert_str_at_cursor_position(character.as_str(), input_style);
    }
}

#[test]
fn test_is_empty() {
    let mut c = ComposingText::default();
    assert!(c.is_empty());
    c.insert_str_at_cursor_position("あ", &InputStyle::Direct);
    assert!(!c.is_empty());
    c.stop_composition();
    assert!(c.is_empty());
}

#[test]
fn test_insert_at_cursor_position() {
    let direct = InputStyle::Direct;
    let roman = InputStyle::Roman2Kana;
    // ダイレクト
    {
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("あ", &direct);
        assert_eq!(c.input(), [el("あ", &direct)]);
        assert_eq!(c.convert_target(), "あ");
        assert_eq!(c.convert_target_cursor_position(), 1);

        c.insert_str_at_cursor_position("ん", &direct);
        assert_eq!(
            c,
            ComposingText::new(
                2,
                vec![el("あ", &direct), el("ん", &direct)],
                "あん".to_owned()
            )
        );
    }
    // ローマ字
    {
        let input_style = &roman;
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("a", input_style);
        assert_eq!(c.input(), [el("a", input_style)]);
        assert_eq!(c.convert_target(), "あ");
        assert_eq!(c.convert_target_cursor_position(), 1);

        c.insert_str_at_cursor_position("k", input_style);
        assert_eq!(
            c,
            ComposingText::new(
                2,
                vec![el("a", input_style), el("k", input_style)],
                "あk".to_owned()
            )
        );

        c.insert_str_at_cursor_position("i", input_style);
        assert_eq!(
            c,
            ComposingText::new(
                2,
                vec![
                    el("a", input_style),
                    el("k", input_style),
                    el("i", input_style)
                ],
                "あき".to_owned()
            )
        );
    }
    // ローマ字で一気に入力
    {
        let input_style = &roman;
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("akafa", input_style);
        assert_eq!(
            c.input(),
            [
                el("a", input_style),
                el("k", input_style),
                el("a", input_style),
                el("f", input_style),
                el("a", input_style)
            ]
        );
        assert_eq!(c.convert_target(), "あかふぁ");
        assert_eq!(c.convert_target_cursor_position(), 4);
    }
    // ローマ字の特殊ケース(促音)
    {
        let mut c = ComposingText::default();
        sequential_input(&mut c, "itte", &roman);
        assert_eq!(
            c.input(),
            [
                el("i", &roman),
                el("t", &roman),
                el("t", &roman),
                el("e", &roman)
            ]
        );
        assert_eq!(c.convert_target(), "いって");
        assert_eq!(c.convert_target_cursor_position(), 3);
    }
    // ローマ字の特殊ケース(撥音)
    {
        let mut c = ComposingText::default();
        sequential_input(&mut c, "anta", &roman);
        assert_eq!(
            c.input(),
            [
                el("a", &roman),
                el("n", &roman),
                el("t", &roman),
                el("a", &roman)
            ]
        );
        assert_eq!(c.convert_target(), "あんた");
        assert_eq!(c.convert_target_cursor_position(), 3);
    }
    // ミックス
    {
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("a", &direct);
        assert_eq!(c.input(), [el("a", &direct)]);
        assert_eq!(c.convert_target(), "a");
        assert_eq!(c.convert_target_cursor_position(), 1);

        c.insert_str_at_cursor_position("k", &roman);
        assert_eq!(
            c,
            ComposingText::new(2, vec![el("a", &direct), el("k", &roman)], "ak".to_owned())
        );

        c.insert_str_at_cursor_position("i", &roman);
        assert_eq!(
            c,
            ComposingText::new(
                2,
                vec![el("a", &direct), el("k", &roman), el("i", &roman)],
                "aき".to_owned()
            )
        );
    }
}

#[test]
fn test_moving_cursor_and_insert() {
    let roman = InputStyle::Roman2Kana;
    let fz = frozen();
    // Note: 末尾以外の位置で入力すると、入力+{cs}が入力される。
    // {cs}{cs}は{cs}に置換されるので、2つ以上が並ぶことはない
    {
        let mut c = ComposingText::default();
        sequential_input(&mut c, "nana", &roman);
        _ = c.move_cursor_from_cursor_position(-1);
        c.insert_str_at_cursor_position("n", &roman);
        assert_eq!(c.convert_target(), "なnな");
        _ = c.move_cursor_from_cursor_position(1);
        assert_eq!(c.convert_target(), "なnな");
        assert_eq!(
            c.input(),
            [
                el("n", &roman),
                el("a", &roman),
                el("n", &roman),
                cs(&fz),
                el("n", &roman),
                el("a", &roman)
            ]
        );
        assert_eq!(c.convert_target_cursor_position(), 3);
    }
    {
        // {cs}が2つ並ぶことはない
        let mut c = ComposingText::default();
        sequential_input(&mut c, "nana", &roman);
        _ = c.move_cursor_from_cursor_position(-1);
        c.insert_str_at_cursor_position("k", &roman);
        assert_eq!(c.convert_target(), "なkな");
        assert_eq!(
            c.input(),
            [
                el("n", &roman),
                el("a", &roman),
                el("k", &roman),
                cs(&fz),
                el("n", &roman),
                el("a", &roman)
            ]
        );
        assert_eq!(c.convert_target_cursor_position(), 2);
        c.insert_str_at_cursor_position("a", &roman);
        assert_eq!(c.convert_target(), "なかな");
        assert_eq!(
            c.input(),
            [
                el("n", &roman),
                el("a", &roman),
                el("k", &roman),
                el("a", &roman),
                cs(&fz),
                el("n", &roman),
                el("a", &roman)
            ]
        );
        assert_eq!(c.convert_target_cursor_position(), 2);
    }
    {
        let mut c = ComposingText::default();
        sequential_input(&mut c, "sai", &roman);
        _ = c.move_cursor_from_cursor_position(-2);
        c.insert_str_at_cursor_position("xs", &roman);
        _ = c.move_cursor_from_cursor_position(2);
        c.insert_str_at_cursor_position("zu", &roman);
        assert_eq!(
            c.input(),
            [
                el("x", &roman),
                el("s", &roman),
                cs(&fz),
                el("s", &roman),
                el("a", &roman),
                el("i", &roman),
                el("z", &roman),
                el("u", &roman)
            ]
        );
        assert_eq!(c.convert_target(), "xsさいず");
        assert_eq!(c.convert_target_cursor_position(), 5);
    }
    {
        let mut c = ComposingText::default();
        sequential_input(&mut c, "y", &roman);
        _ = c.move_cursor_from_cursor_position(-1);
        c.insert_str_at_cursor_position("k", &roman);
        _ = c.move_cursor_from_cursor_position(2);
        c.insert_str_at_cursor_position("a", &roman);
        assert_eq!(
            c.input(),
            [el("k", &roman), cs(&fz), el("y", &roman), el("a", &roman)]
        );
        assert_eq!(c.convert_target(), "kや"); // 「きゃ」にはならない
        assert_eq!(c.convert_target_cursor_position(), 2);
    }
}

#[test]
fn test_delete_forward() -> TestResult {
    let direct = InputStyle::Direct;
    let roman = InputStyle::Roman2Kana;
    let fz = frozen();
    // ダイレクト
    {
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("あいうえお", &direct); // あいうえお|
        _ = c.move_cursor_from_cursor_position(-3); // あい|うえお
        // 「う」を消す
        c.delete_forward_from_cursor_position(1); // あい|えお
        assert_eq!(
            c.input(),
            [
                el("あ", &direct),
                el("い", &direct),
                cs(&fz),
                el("え", &direct),
                el("お", &direct)
            ]
        );
        assert_eq!(c.convert_target(), "あいえお");
        assert_eq!(c.convert_target_cursor_position(), 2);
    }

    // ローマ字（危険なケース）
    {
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("akafa", &roman); // あかふぁ|
        _ = c.move_cursor_from_cursor_position(-1); // あかふ|ぁ
        // 「ぁ」を消す
        c.delete_forward_from_cursor_position(1); // あかふ
        assert_eq!(
            c.input(),
            [
                el("a", &roman),
                el("k", &roman),
                el("a", &roman),
                el("ふ", &fz)
            ]
        );
        assert_eq!(c.convert_target(), "あかふ");
        assert_eq!(c.convert_target_cursor_position(), 3);
    }
    // カスタム (危険なケース)
    {
        let table = InputTable::from_pairs([
            (vec![kp("o")], vec![vc("お"), vc("は")]),
            (
                vec![kp("お"), kp("は"), kp("y")],
                vec![vc("お"), vc("は"), vc("よ"), vc("う")],
            ),
        ])?;
        InputStyleManager::register_input_style(table, "denowb");
        let style = mapped("denowb");
        let mut c = ComposingText::default();
        sequential_input(&mut c, "oy", &style); // おはよう|
        _ = c.move_cursor_from_cursor_position(-3); // お|はよう
        // 「は」を消す
        c.delete_forward_from_cursor_position(1); // お|よう
        assert_eq!(
            c.input(),
            [el("お", &fz), cs(&fz), el("よ", &fz), el("う", &fz)]
        );
        assert_eq!(c.convert_target(), "およう");
        assert_eq!(c.convert_target_cursor_position(), 1);
    }
    // カスタム (循環を含むケース)
    {
        let table = InputTable::from_pairs([
            (vec![kp("a")], vec![vc("あ")]),
            (vec![kp("e")], vec![vc("え")]),
            (vec![kp("あ"), kp("i")], vec![vc("い")]),
            (vec![kp("い"), kp("u")], vec![vc("あ")]),
        ])?;
        InputStyleManager::register_input_style(table, "custom_delete2");
        let style = mapped("custom_delete2");
        let mut c = ComposingText::default();
        sequential_input(&mut c, "eaiu", &style); // えあ|
        _ = c.move_cursor_from_cursor_position(-1); // え|あ
        // 「あ」を消す
        c.delete_forward_from_cursor_position(1); // え|
        assert_eq!(c.input(), [el("e", &style)]);
        assert_eq!(c.convert_target(), "え");
        assert_eq!(c.convert_target_cursor_position(), 1);
    }
    Ok(())
}

#[test]
fn test_moving_cursor_and_delete_forward() {
    let roman = InputStyle::Roman2Kana;
    let fz = frozen();
    // Note: 先端・末尾を含まない範囲を削除すると、削除位置に{cs}が入力される
    // {cs}{cs}は{cs}に置換されるので、2つ以上が並ぶことはない
    {
        let mut c = ComposingText::default();
        sequential_input(&mut c, "txsu", &roman);
        _ = c.move_cursor_from_cursor_position(-2);
        c.delete_forward_from_cursor_position(1);
        _ = c.move_cursor_from_cursor_position(1);
        c.insert_str_at_cursor_position("a", &roman);
        assert_eq!(
            c.input(),
            [
                el("t", &roman),
                cs(&fz),
                el("s", &roman),
                el("u", &roman),
                el("a", &roman)
            ]
        );
        assert_eq!(c.convert_target(), "tすあ");
        assert_eq!(c.convert_target_cursor_position(), 3);
    }
    {
        // {cs}が2つ並ぶことはない
        let mut c = ComposingText::default();
        sequential_input(&mut c, "huransu", &roman);
        assert_eq!(c.convert_target(), "ふらんす");
        _ = c.move_cursor_from_cursor_position(-3);
        c.delete_forward_from_cursor_position(1);
        assert_eq!(c.convert_target(), "ふんす");
        assert_eq!(
            c.input(),
            [
                el("h", &roman),
                el("u", &roman),
                cs(&fz),
                el("n", &roman),
                el("s", &roman),
                el("u", &roman)
            ]
        );
        assert_eq!(c.convert_target_cursor_position(), 1);
        c.delete_forward_from_cursor_position(1);
        assert_eq!(c.convert_target(), "ふす");
        assert_eq!(
            c.input(),
            [el("h", &roman), el("u", &roman), cs(&fz), el("す", &fz)]
        );
        assert_eq!(c.convert_target_cursor_position(), 1);
    }
    {
        let mut c = ComposingText::default();
        sequential_input(&mut c, "atst", &roman);
        _ = c.move_cursor_from_cursor_position(-2);
        c.delete_forward_from_cursor_position(1);
        _ = c.move_cursor_from_cursor_position(1);
        assert_eq!(
            c.input(),
            [el("a", &roman), el("t", &roman), cs(&fz), el("t", &roman)]
        );
        assert_eq!(c.convert_target(), "あtt"); // 「あっt」にはならない
        assert_eq!(c.convert_target_cursor_position(), 3);
    }
}

#[test]
fn test_difference_suffix() {
    let roman = InputStyle::Roman2Kana;
    {
        let mut c1 = ComposingText::default();
        c1.insert_str_at_cursor_position("hasir", &roman);

        let mut c2 = ComposingText::default();
        c2.insert_str_at_cursor_position("hasiru", &roman);

        assert_eq!(c2.difference_suffix(&c1).deleted_input, 0);
        assert_eq!(c2.difference_suffix(&c1).added_input, 1);
    }
    {
        let mut c1 = ComposingText::default();
        c1.insert_str_at_cursor_position("tukatt", &roman);

        let mut c2 = ComposingText::default();
        c2.insert_str_at_cursor_position("tukatte", &roman);

        assert_eq!(c2.difference_suffix(&c1).deleted_input, 0);
        assert_eq!(c2.difference_suffix(&c1).added_input, 1);
    }
}

#[test]
fn test_index_map() -> TestResult {
    let roman = InputStyle::Roman2Kana;
    // ローマ字
    {
        let mut c = ComposingText::default();
        sequential_input(&mut c, "kyouhaiitenkida", &roman);
        let map = c.input_index_to_surface_index_map();
        let at = |i: usize| map.get(&i).copied();

        assert_eq!(at(0), Some(0)); // ""
        assert_eq!(at(1), None); // k
        assert_eq!(at(2), None); // y
        assert_eq!(at(3), Some(2)); // o
        assert_eq!(at(4), Some(3)); // u
        assert_eq!(at(5), None); // h
        assert_eq!(at(6), Some(4)); // a
        assert_eq!(at(7), Some(5)); // i
        assert_eq!(at(8), Some(6)); // i
        assert_eq!(at(9), None); // t
        assert_eq!(at(10), Some(7)); // e
        assert_eq!(at(11), None); // n
        assert_eq!(at(12), None); // k
        assert_eq!(at(13), Some(9)); // i
        assert_eq!(at(14), None); // d
        assert_eq!(at(15), Some(10)); // a
    }
    // ローマ字 (composition-separatorがあるケース)
    {
        let mut c = ComposingText::default();
        sequential_input(&mut c, "aka", &roman);
        c.insert_at_cursor_position(vec![cs(&roman)]);
        let map = c.input_index_to_surface_index_map();
        let at = |i: usize| map.get(&i).copied();

        assert_eq!(at(0), Some(0)); // ""
        assert_eq!(at(1), Some(1)); // a
        assert_eq!(at(2), None); // k
        assert_eq!(at(3), Some(2)); // a
        assert_eq!(at(4), Some(2)); // {cs}
    }
    // カスタム (循環を含むケース)
    {
        let table = InputTable::from_pairs([
            (vec![kp("a")], vec![vc("あ")]),
            (vec![kp("i")], vec![vc("い")]),
            (vec![kp("あ"), kp("い"), kp("u")], vec![vc("あ")]),
            (vec![kp("e")], vec![vc("え")]),
        ])?;
        InputStyleManager::register_input_style(table, "custom_indexmap_aiaiue");
        let style = mapped("custom_indexmap_aiaiue");
        let mut c = ComposingText::default();
        sequential_input(&mut c, "aiuaiue", &style);
        let map = c.input_index_to_surface_index_map();
        let at = |i: usize| map.get(&i).copied();

        assert_eq!(at(0), Some(0)); // ""
        assert_eq!(at(1), None); // a
        assert_eq!(at(2), None); // i
        assert_eq!(at(3), Some(1)); // u
        assert_eq!(at(4), None); // a
        assert_eq!(at(5), None); // i
        assert_eq!(at(6), Some(2)); // u
        assert_eq!(at(7), Some(3)); // e
    }
    {
        // ローマ字
        InputStyleManager::register_input_style(
            InputTable::from_pairs([
                (vec![kp("k"), kp("i")], vec![]),
                (vec![kp("a")], vec![vc("あ")]),
            ])?,
            "test-empty-ki",
        );
        let style = mapped("test-empty-ki");
        let mut c = ComposingText::default();
        sequential_input(&mut c, "ki", &style);
        assert_eq!(c.convert_target(), "");
        assert_eq!(c.input().len(), 2);
        let map = c.input_index_to_surface_index_map();
        let at = |i: usize| map.get(&i).copied();
        assert_eq!(at(0), Some(0)); // ""
        assert_eq!(at(1), None); // k
        assert_eq!(at(2), Some(0)); // i
    }
    // 逆引き
    {
        let mut c = ComposingText::default();
        sequential_input(&mut c, "sakujoshori", &roman);
        let map = c.input_index_to_surface_index_map();
        let target = characters(c.convert_target());
        let reversed_map: Vec<String> = (0..=target.len())
            .filter_map(|i| {
                if map.values().any(|v| *v == i) {
                    Some(
                        target
                            .iter()
                            .take(i)
                            .map(Character::as_str)
                            .collect::<String>(),
                    )
                } else {
                    None
                }
            })
            .collect();
        assert!(!reversed_map.contains(&"さくじ".to_owned()));
        assert!(!reversed_map.contains(&"さくじょし".to_owned()));
    }
    Ok(())
}

#[test]
fn test_n_end_of_text_conversion() {
    let elements = [
        el("n", &InputStyle::Roman2Kana),
        cs(&InputStyle::Roman2Kana),
    ];
    assert_eq!(ComposingText::get_convert_target(&elements), "ん");
}

#[test]
fn test_n_end_of_text_composition() {
    let roman = InputStyle::Roman2Kana;
    let mut c = ComposingText::default();
    c.insert_str_at_cursor_position("a", &roman);
    c.insert_str_at_cursor_position("n", &roman);
    assert_eq!(c.convert_target(), "あn");
    c.insert_at_cursor_position(vec![cs(&roman)]);
    assert_eq!(c.convert_target(), "あん");
    c.insert_str_at_cursor_position("i", &roman);
    assert_eq!(c.convert_target(), "あんい");
    c.delete_backward_from_cursor_position(1);
    assert_eq!(c.convert_target(), "あん");
    c.delete_backward_from_cursor_position(1);
    assert_eq!(c.convert_target(), "あ");
    assert_eq!(c.input(), [el("a", &roman)]);
    c.insert_at_cursor_position(vec![cs(&roman)]);
    assert_eq!(c.convert_target(), "あ");
    c.insert_at_cursor_position(vec![cs(&roman)]);
    assert_eq!(c.convert_target(), "あ");
}

#[test]
fn test_end_of_text_deletion() {
    let roman = InputStyle::Roman2Kana;
    let mut c = ComposingText::default();
    c.insert_str_at_cursor_position("a", &roman);
    c.insert_str_at_cursor_position("n", &roman);
    assert_eq!(c.convert_target(), "あn");
    for _ in 0..5 {
        c.insert_at_cursor_position(vec![cs(&roman)]);
    }
    assert_eq!(c.convert_target(), "あん");
    c.delete_backward_from_cursor_position(1);
    assert_eq!(c.convert_target(), "あ");
    assert_eq!(c.input(), [el("a", &roman)]);
}

#[test]
fn test_prefix_complete_with_n_input() {
    let roman = InputStyle::Roman2Kana;
    let mut c = ComposingText::default();
    for s in ["d", "a", "n", "b", "a", "s", "u"] {
        c.insert_str_at_cursor_position(s, &roman);
    }
    assert_eq!(c.convert_target(), "だんばす");
    c.prefix_complete(&ComposingCount::SurfaceCount(2));
    assert_eq!(c.convert_target(), "ばす");
    assert_eq!(
        c.input().first(),
        Some(&InputElement::new(
            InputPiece::Character(ch("ば")),
            frozen()
        ))
    );
}

#[test]
fn test_prefix_complete_with_azik() {
    let azik = InputStyle::Mapped(InputTableID::DefaultAZIK);
    let mut c = ComposingText::default();
    c.insert_str_at_cursor_position("s", &azik);
    c.insert_str_at_cursor_position("z", &azik);
    c.insert_str_at_cursor_position("z", &azik);
    c.insert_str_at_cursor_position("z", &azik);
    assert_eq!(c.convert_target(), "さんざん");
    c.prefix_complete(&ComposingCount::SurfaceCount(3));
    assert_eq!(c.convert_target(), "ん");
    assert_eq!(
        c.input().first(),
        Some(&InputElement::new(
            InputPiece::Character(ch("ん")),
            frozen()
        ))
    );
}
