//! wave 0（Entry・InputTables）の単体テスト。
//! Swift 側に Entry・InputTables だけで完結するテストは無い（MAP.md の「テスト対応表」参照）ので、
//! 元のソースから読み取った挙動を確かめる。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。固定の入力・同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::input_management::input_tables::{
    InputPiece, InputTableMap, KeyElement, Modifier, ValueElement, construct_piece_map,
    default_azik_map, default_azik_piece_map, default_kana_jis_map, default_kana_jis_piece_map,
    default_kana_us_map, default_kana_us_piece_map, default_roman_to_kana_map,
    default_roman_to_kana_piece_map,
};
use swift_utils::Character;

fn hash_of(e: &DicdataElement) -> u64 {
    let mut h = DefaultHasher::new();
    e.hash(&mut h);
    h.finish()
}

fn element(word: &str, value: f32, adjust: f32) -> DicdataElement {
    DicdataElement::new(
        word,
        "か",
        1,
        2,
        3,
        value,
        adjust,
        DicdataElementMetadata::EMPTY,
    )
}

#[test]
fn cid_and_mid_values() {
    assert_eq!(CIDData::Bos.cid(), 0);
    assert_eq!(CIDData::記号.cid(), 5);
    assert_eq!(CIDData::係助詞ハ.cid(), 261);
    assert_eq!(CIDData::助動詞デス基本形.cid(), 460);
    assert_eq!(CIDData::一般名詞.cid(), 1285);
    assert_eq!(CIDData::固有名詞.cid(), 1288);
    assert_eq!(CIDData::人名一般.cid(), 1289);
    assert_eq!(CIDData::人名姓.cid(), 1290);
    assert_eq!(CIDData::人名名.cid(), 1291);
    assert_eq!(CIDData::固有名詞組織.cid(), 1292);
    assert_eq!(CIDData::地名一般.cid(), 1293);
    assert_eq!(CIDData::数.cid(), 1295);
    assert_eq!(CIDData::Eos.cid(), 1316);
    assert_eq!(CIDData::TOTAL_COUNT, 1319);
    assert_eq!(MIDData::Bos.mid(), 500);
    assert_eq!(MIDData::Eos.mid(), 500);
    assert_eq!(MIDData::一般.mid(), 501);
    assert_eq!(MIDData::人名姓.mid(), 344);
    assert_eq!(MIDData::人名名.mid(), 370);
    assert_eq!(MIDData::組織.mid(), 378);
    assert_eq!(MIDData::年.mid(), 237);
    assert_eq!(MIDData::英単語.mid(), 40);
    assert_eq!(MIDData::数.mid(), 452);
    assert_eq!(MIDData::小さい数字.mid(), 361);
    assert_eq!(MIDData::絵文字.mid(), 501);
    assert_eq!(MIDData::TOTAL_COUNT, 503);
}

#[test]
fn is_joshi_boundaries() {
    assert!(!CIDData::is_joshi(146));
    assert!(CIDData::is_joshi(147));
    assert!(CIDData::is_joshi(368));
    assert!(!CIDData::is_joshi(369));
    assert!(!CIDData::is_joshi(i64::MIN));
    assert!(!CIDData::is_joshi(i64::MAX));
}

#[test]
fn bos_and_eos_data() {
    let bos = DicdataElement::bos_data();
    assert_eq!((bos.lcid, bos.rcid, bos.mid), (0, 0, 500));
    assert!(bos.word.is_empty() && bos.ruby.is_empty());
    assert_eq!(bos.value().to_bits(), 0.0f32.to_bits());
    let eos = DicdataElement::eos_data();
    assert_eq!((eos.lcid, eos.rcid, eos.mid), (1316, 1316, 500));
}

#[test]
fn value_is_capped_at_zero() {
    assert!((element("a", -3.5, -1.0).value() + 4.5).abs() < f32::EPSILON);
    assert_eq!(element("a", 2.0, 1.0).value().to_bits(), 0.0f32.to_bits());
    // Swift の `min(.zero, x)` は `x < 0 ? x : 0`。負のゼロと NaN は +0.0 になる。
    assert_eq!(element("a", -0.0, -0.0).value().to_bits(), 0.0f32.to_bits());
    assert_eq!(
        element("a", f32::NAN, 0.0).value().to_bits(),
        0.0f32.to_bits()
    );
    assert_eq!(
        element("a", f32::NEG_INFINITY, 0.0).value(),
        f32::NEG_INFINITY
    );
}

#[test]
fn adjusted_data_adds_to_adjust_only() {
    let e = element("a", -5.0, -1.0).adjusted_data(-2.0);
    assert!((e.base_value + 5.0).abs() < f32::EPSILON);
    assert!((e.adjust + 3.0).abs() < f32::EPSILON);
}

#[test]
fn equality_ignores_value_and_hash_ignores_mid() {
    let a = element("あ", -1.0, 0.0);
    let b = element("あ", -9.0, -1.0);
    assert_eq!(a, b);
    assert_eq!(hash_of(&a), hash_of(&b));

    // `==` は mid を比べるが、Hash は mid を使わない（元のまま）。
    let mut c = element("あ", -1.0, 0.0);
    c.mid = 99;
    assert_ne!(a, c);
    assert_eq!(hash_of(&a), hash_of(&c));

    let mut d = element("あ", -1.0, 0.0);
    d.metadata = DicdataElementMetadata::IS_LEARNED;
    assert_ne!(a, d);
    assert_ne!(hash_of(&a), hash_of(&d));
    let mut e = element("あ", -1.0, 0.0);
    e.lcid = 7;
    assert_ne!(a, e);
}

#[test]
fn string_fields_compare_canonically() {
    let precomposed = element("が", 0.0, 0.0);
    let decomposed = element("か\u{3099}", 0.0, 0.0);
    assert_eq!(precomposed, decomposed);
    assert_eq!(hash_of(&precomposed), hash_of(&decomposed));
}

#[test]
fn metadata_option_set() {
    let both = DicdataElementMetadata::IS_LEARNED | DicdataElementMetadata::IS_FROM_USER_DICTIONARY;
    assert_eq!(both.raw_value(), 3);
    assert!(both.contains(DicdataElementMetadata::IS_LEARNED));
    assert!(both.contains(DicdataElementMetadata::EMPTY));
    assert!(!DicdataElementMetadata::IS_LEARNED.contains(both));
    let mut m = both;
    m.remove(DicdataElementMetadata::IS_LEARNED);
    assert_eq!(m, DicdataElementMetadata::IS_FROM_USER_DICTIONARY);
    m.insert(DicdataElementMetadata::IS_LEARNED);
    assert_eq!(m, both);
    assert!(DicdataElementMetadata::EMPTY.is_empty());
}

#[test]
fn debug_description_format() {
    let mut e = DicdataElement::new(
        "漢字",
        "かんじ",
        10,
        11,
        12,
        -5.5,
        -0.25,
        DicdataElementMetadata::IS_LEARNED,
    );
    assert_eq!(
        e.debug_description(),
        "(ruby: かんじ, word: 漢字, cid: (10, 11), mid: 12, value: -5.5+-0.25=-5.75, metadata: (isLearned: true, isFromUserDictionary: false))"
    );
    e.base_value = 1.0;
    e.adjust = 0.0;
    assert!(e.debug_description().contains("value: 1.0+0.0=0.0"));
}

#[test]
fn from_ruby_uses_ruby_as_word() {
    let e = DicdataElement::from_ruby("あ", 4, 5, -1.0, 0.0, DicdataElementMetadata::EMPTY);
    assert_eq!(
        (e.word.as_str(), e.ruby.as_str(), e.lcid, e.rcid),
        ("あ", "あ", 4, 4)
    );
}

#[test]
fn table_sizes_match_source() {
    assert_eq!(default_roman_to_kana_map().len(), 292);
    // 元の表の件数 + additionalMapping の新規キー
    assert_eq!(default_roman_to_kana_piece_map().len(), 292 + 3);
    assert_eq!(default_azik_piece_map().len(), 611 + 1);
    assert_eq!(default_kana_jis_piece_map().len(), 121 + 2);
    assert_eq!(default_kana_us_piece_map().len(), 118 + 1);
}

fn ch(s: &str) -> Character {
    Character::new(s).expect("one grapheme")
}

fn keys(s: &str) -> Vec<KeyElement> {
    swift_utils::characters(s)
        .into_iter()
        .map(|c| KeyElement::Piece(InputPiece::Character(c)))
        .collect()
}

fn values(s: &str) -> Vec<ValueElement> {
    swift_utils::characters(s)
        .into_iter()
        .map(ValueElement::Character)
        .collect()
}

#[test]
fn roman_table_order_and_lookup() {
    let map = default_roman_to_kana_piece_map();
    let (first_key, first_value) = &map.entries()[0];
    assert_eq!(first_key, &keys("a"));
    assert_eq!(first_value, &values("あ"));
    assert_eq!(map.get(&keys("kya")), Some(values("きゃ").as_slice()));
    // 表の件数ぶんのあとに additionalMapping が先に宣言した順で並ぶ
    let tail: Vec<_> = map.entries()[292..]
        .iter()
        .map(|(k, _)| k.clone())
        .collect();
    assert_eq!(
        tail,
        vec![
            vec![KeyElement::Piece(InputPiece::CompositionSeparator)],
            vec![
                KeyElement::Piece(InputPiece::Character(ch("n"))),
                KeyElement::Piece(InputPiece::CompositionSeparator)
            ],
            vec![
                KeyElement::Piece(InputPiece::Character(ch("n"))),
                KeyElement::Any1
            ],
        ]
    );
    assert_eq!(
        map.get(&tail[2]),
        Some([ValueElement::Character(ch("ん")), ValueElement::Any1].as_slice())
    );
    assert_eq!(map.get(&tail[0]), Some([].as_slice()));
}

#[test]
fn additional_mapping_does_not_override_existing_keys() {
    // 元の表に "nn" は有るが、additionalMapping のキーは [n, any1] で別物。表側の値が先に有るキーは変わらない。
    let map = default_roman_to_kana_piece_map();
    assert_eq!(map.get(&keys("nn")), Some(values("ん").as_slice()));
}

#[test]
fn kana_jis_additional_key_piece() {
    let map = default_kana_jis_piece_map();
    let key = vec![KeyElement::Piece(InputPiece::Key {
        intention: Some(ch("0")),
        input: ch("0"),
        modifiers: [Modifier::Shift].into_iter().collect(),
    })];
    assert_eq!(map.get(&key), Some(values("を").as_slice()));
}

#[test]
fn azik_and_us_tables_have_separator_rule_last() {
    for map in [default_azik_piece_map(), default_kana_us_piece_map()] {
        let (key, value) = map.entries().last().expect("non-empty");
        assert_eq!(
            key,
            &vec![KeyElement::Piece(InputPiece::CompositionSeparator)]
        );
        assert!(value.is_empty());
    }
    assert_eq!(
        default_azik_piece_map().get(&keys("ka")),
        Some(values("か").as_slice())
    );
    assert_eq!(
        default_kana_us_piece_map().get(&keys("か「")),
        Some(values("が").as_slice())
    );
}

/// 元の Swift ソース（`engine/Sources/.../InputTables/*.swift`）を、データを書き出した手順とは別に読み直し、
/// 4 つの表を全件・同じ順序で突き合わせる。
#[test]
fn tables_match_swift_source_entry_by_entry() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Sources/KanaKanjiConverterModule/InputManagement/InputTables");
    let cases: [(&str, &[(&str, &str)]); 4] = [
        ("defaultRoman2Kana.swift", default_roman_to_kana_map()),
        ("defaultAzik.swift", default_azik_map()),
        ("defaultKanaJIS.swift", default_kana_jis_map()),
        ("defaultKanaUS.swift", default_kana_us_map()),
    ];
    for (file, table) in cases {
        let source = std::fs::read_to_string(dir.join(file)).expect("swift source");
        let mut parsed: Vec<(String, String)> = Vec::new();
        for line in source.lines() {
            if line.contains("additionalMapping") {
                break;
            }
            let code = line.split("//").next().unwrap_or("").trim();
            // `"key": "value",`（キー・値にエスケープや引用符は無い）
            let parts: Vec<&str> = code.split('"').collect();
            if parts.len() >= 5
                && parts.first() == Some(&"")
                && parts.get(2).map(|p| p.trim()) == Some(":")
            {
                parsed.push((parts[1].to_string(), parts[3].to_string()));
            }
        }
        let actual: Vec<(String, String)> = table
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        assert_eq!(actual.len(), parsed.len(), "{file}: entry count");
        assert_eq!(actual, parsed, "{file}");
    }
}

fn piece(c: &str) -> KeyElement {
    KeyElement::Piece(InputPiece::Character(ch(c)))
}

#[test]
fn merge_keeping_first_keeps_existing_values_and_appends_new_keys() {
    let mut map = InputTableMap::from_unique_pairs([
        (vec![piece("a")], values("あ")),
        (vec![piece("b")], values("い")),
    ])
    .expect("unique");
    map.merge_keeping_first([
        (vec![piece("b")], values("う")), // 既にある: 元の値を残す
        (vec![piece("c")], values("え")), // 新しい: 末尾へ
        (vec![piece("a")], values("お")),
    ]);
    assert_eq!(map.len(), 3);
    assert_eq!(map.get(&[piece("a")]), Some(values("あ").as_slice()));
    assert_eq!(map.get(&[piece("b")]), Some(values("い").as_slice()));
    assert_eq!(map.get(&[piece("c")]), Some(values("え").as_slice()));
    assert_eq!(
        map.entries()
            .iter()
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>(),
        vec![vec![piece("a")], vec![piece("b")], vec![piece("c")]]
    );
}

#[test]
fn construct_piece_map_prefers_base_over_additional_and_rejects_duplicate_keys() {
    let map = construct_piece_map(
        &[("a", "あ")],
        vec![
            (vec![piece("a")], values("い")),
            (vec![piece("b")], values("う")),
        ],
    )
    .expect("ok");
    assert_eq!(map.get(&[piece("a")]), Some(values("あ").as_slice()));
    assert_eq!(map.len(), 2);
    // Swift の `OrderedDictionary(uniqueKeysWithValues:)` はキーが重なると停止する。Rust は Err。
    assert!(construct_piece_map(&[("a", "あ"), ("a", "い")], vec![]).is_err());
    // 正規等価なキーも重なる扱い
    assert!(construct_piece_map(&[("が", "x"), ("か\u{3099}", "y")], vec![]).is_err());
}
