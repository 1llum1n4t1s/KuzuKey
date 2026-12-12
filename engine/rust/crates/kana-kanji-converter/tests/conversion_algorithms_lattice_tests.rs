//! `Tests/KanaKanjiConverterModuleTests/ConversionAlgorithms/LatticeTests.swift`
//!
//! 期待値は元のまま。添字の確認は `indices[i]`（範囲外は停止）を `get(i)` に置き換えた。

use kana_kanji_converter::conversion_algorithms::{DualIndex, LatticeDualIndexMap};
use kana_kanji_converter::input_management::{
    ComposingText, InputElement, InputPiece, InputStyle, InputStyleManager, InputTable,
    InputTableID, KeyElement, ValueElement,
};
use swift_utils::Character;

#[expect(
    clippy::expect_used,
    reason = "テストのリテラルは必ず 1 文字（Swift の Character(\"x\") と同じ）"
)]
fn ch(s: &str) -> Character {
    Character::new(s).expect("single grapheme literal")
}

fn sequential_input(composing_text: &mut ComposingText, sequence: &str, input_style: &InputStyle) {
    for c in swift_utils::characters(sequence) {
        composing_text.insert_str_at_cursor_position(c.as_str(), input_style);
    }
}

fn both(input_index: usize, surface_index: usize) -> DualIndex {
    DualIndex::BothIndex {
        input_index,
        surface_index,
    }
}

#[test]
fn test_dual_index_map() -> Result<(), Box<dyn std::error::Error>> {
    // ローマ字
    {
        let mut c = ComposingText::default();
        sequential_input(&mut c, "kyakkansi", &InputStyle::Roman2Kana);
        let lattice_dual_index_map = LatticeDualIndexMap::new(&c);
        let indices = lattice_dual_index_map.indices(
            c.input().len(),
            swift_utils::characters(c.convert_target()).len(),
        );
        assert_eq!(indices.first().copied(), Some(both(0, 0))); // ""
        assert_eq!(indices.get(1).copied(), Some(DualIndex::InputIndex(1))); // k
        assert_eq!(indices.get(2).copied(), Some(DualIndex::InputIndex(2))); // ky
        assert_eq!(indices.get(3).copied(), Some(DualIndex::SurfaceIndex(1))); // "きゃ"
        assert_eq!(indices.get(4).copied(), Some(both(3, 2))); // きゃ
        assert_eq!(indices.get(5).copied(), Some(DualIndex::InputIndex(4))); // kyak
        assert_eq!(indices.get(6).copied(), Some(DualIndex::InputIndex(5))); // kyakk
        assert_eq!(indices.get(7).copied(), Some(DualIndex::SurfaceIndex(3))); // きゃっ
        assert_eq!(indices.get(8).copied(), Some(both(6, 4))); // きゃっか
        assert_eq!(indices.get(9).copied(), Some(DualIndex::InputIndex(7))); // kyakkan
        assert_eq!(indices.get(10).copied(), Some(DualIndex::InputIndex(8))); // kyakkans
        assert_eq!(indices.get(11).copied(), Some(DualIndex::SurfaceIndex(5))); // きゃっかん
        assert_eq!(indices.len(), 12); // 末尾は取り扱わない
    }
    // ローマ字
    {
        let mut c = ComposingText::default();
        sequential_input(&mut c, "kan", &InputStyle::Roman2Kana);
        c.insert_at_cursor_position(vec![InputElement::new(
            InputPiece::CompositionSeparator,
            InputStyle::Roman2Kana,
        )]);
        let lattice_dual_index_map = LatticeDualIndexMap::new(&c);
        let indices = lattice_dual_index_map.indices(
            c.input().len(),
            swift_utils::characters(c.convert_target()).len(),
        );
        assert_eq!(indices.first().copied(), Some(both(0, 0))); // ""
        assert_eq!(indices.get(1).copied(), Some(DualIndex::InputIndex(1))); // k
        assert_eq!(indices.get(2).copied(), Some(both(2, 1))); // ka
        assert_eq!(indices.get(3).copied(), Some(DualIndex::InputIndex(3))); // "kan"
        assert_eq!(indices.len(), 4); // 末尾は取り扱わない
    }
    // ローマ字
    {
        let mut c = ComposingText::default();
        sequential_input(&mut c, "kan", &InputStyle::Roman2Kana);
        c.insert_at_cursor_position(vec![InputElement::new(
            InputPiece::CompositionSeparator,
            InputStyle::Roman2Kana,
        )]);
        sequential_input(&mut c, "i", &InputStyle::Roman2Kana);
        let lattice_dual_index_map = LatticeDualIndexMap::new(&c);
        let indices = lattice_dual_index_map.indices(
            c.input().len(),
            swift_utils::characters(c.convert_target()).len(),
        );
        assert_eq!(indices.first().copied(), Some(both(0, 0))); // ""
        assert_eq!(indices.get(1).copied(), Some(DualIndex::InputIndex(1))); // k
        assert_eq!(indices.get(2).copied(), Some(both(2, 1))); // ka
        assert_eq!(indices.get(3).copied(), Some(DualIndex::InputIndex(3))); // "kan"
        assert_eq!(indices.get(4).copied(), Some(both(4, 2))); // "かん"
        assert_eq!(indices.len(), 5); // 末尾は取り扱わない
    }
    // ローマ字
    {
        InputStyleManager::register_input_style(
            InputTable::from_pairs([
                (
                    vec![
                        KeyElement::Piece(InputPiece::Character(ch("k"))),
                        KeyElement::Piece(InputPiece::Character(ch("i"))),
                    ],
                    Vec::<ValueElement>::new(),
                ),
                (
                    vec![KeyElement::Piece(InputPiece::Character(ch("a")))],
                    vec![ValueElement::Character(ch("あ"))],
                ),
            ])
            .map_err(|e| format!("{e:?}"))?,
            "test",
        );
        let style = InputStyle::Mapped(InputTableID::TableName("test".to_owned()));
        let mut c = ComposingText::default();
        sequential_input(&mut c, "ki", &style);
        assert_eq!(c.convert_target(), "");
        assert_eq!(c.input().len(), 2);
        {
            let lattice_dual_index_map = LatticeDualIndexMap::new(&c);
            let indices = lattice_dual_index_map.indices(
                c.input().len(),
                swift_utils::characters(c.convert_target()).len(),
            );
            assert_eq!(indices.first().copied(), Some(DualIndex::InputIndex(0))); // "k-"
            assert_eq!(indices.get(1).copied(), Some(DualIndex::InputIndex(1))); // "i-"
            assert_eq!(indices.len(), 2); // 末尾は取り扱わない
        }
        sequential_input(&mut c, "a", &style);
        assert_eq!(c.convert_target(), "あ");
        assert_eq!(c.input().len(), 3);
        {
            let lattice_dual_index_map = LatticeDualIndexMap::new(&c);
            let map = c.input_index_to_surface_index_map();
            assert_eq!(map.get(&0).copied(), Some(0)); // ""
            assert_eq!(map.get(&1).copied(), Some(1)); // a-
            assert_eq!(map.get(&2).copied(), None); // a-
            assert_eq!(map.len(), 3); // 末尾は取り扱わない
            let indices = lattice_dual_index_map.indices(
                c.input().len(),
                swift_utils::characters(c.convert_target()).len(),
            );
            assert_eq!(indices.first().copied(), Some(both(0, 0))); // ""
            assert_eq!(indices.get(1).copied(), Some(DualIndex::InputIndex(1))); // a-
            assert_eq!(indices.get(2).copied(), Some(DualIndex::InputIndex(2))); // a-
            assert_eq!(indices.len(), 3); // 末尾は取り扱わない
        }
    }
    Ok(())
}
