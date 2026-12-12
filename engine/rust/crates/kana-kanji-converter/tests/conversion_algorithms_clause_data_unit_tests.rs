//! `Tests/KanaKanjiConverterModuleTests/ConversionAlgorithms/ClauseDataUnitTests.swift`
//!
//! 期待値は元のまま。

use kana_kanji_converter::conversion_algorithms::LatticeRange;
use kana_kanji_converter::converter_api::ClauseDataUnit;

#[test]
fn test_merge() {
    {
        let mut unit1 = ClauseDataUnit::new();
        unit1.text = "僕が".to_owned();
        unit1.ranges = vec![LatticeRange::Input { from: 0, to: 3 }];
        unit1.mid = 0;
        unit1.next_lcid = 0;

        let mut unit2 = ClauseDataUnit::new();
        unit2.text = "走る".to_owned();
        unit2.ranges = vec![LatticeRange::Input { from: 3, to: 6 }];
        unit2.mid = 1;
        unit2.next_lcid = 1;

        unit1.merge(&unit2);
        assert_eq!(unit1.text, "僕が走る");
        assert_eq!(
            unit1.ranges,
            vec![
                LatticeRange::Input { from: 0, to: 3 },
                LatticeRange::Input { from: 3, to: 6 }
            ]
        );
        assert_eq!(unit1.next_lcid, 1);
        assert_eq!(unit1.mid, 0);
    }

    {
        let mut unit1 = ClauseDataUnit::new();
        unit1.text = "君は".to_owned();
        unit1.ranges = vec![LatticeRange::Input { from: 0, to: 3 }];
        unit1.mid = 0;
        unit1.next_lcid = 0;

        let mut unit2 = ClauseDataUnit::new();
        unit2.text = "笑った".to_owned();
        unit2.ranges = vec![LatticeRange::Input { from: 3, to: 7 }];
        unit2.mid = 3;
        unit2.next_lcid = 3;

        unit1.merge(&unit2);
        assert_eq!(unit1.text, "君は笑った");
        assert_eq!(
            unit1.ranges,
            vec![
                LatticeRange::Input { from: 0, to: 3 },
                LatticeRange::Input { from: 3, to: 7 }
            ]
        );
        assert_eq!(unit1.next_lcid, 3);
        assert_eq!(unit1.mid, 0);
    }
}
