//! `Tests/KanaKanjiConverterModuleWithDefaultDictionaryTests/DicdataStoreTests/DicdataStoreTests.swift` のうち、
//! DicdataStore だけで動くものの移植（11 件）。期待値は元のまま。
//!
//! 元は `DicdataStore.withDefaultDictionary()`（Converter 側の拡張）で標準辞書を引く。ここでは同じ辞書
//! （`azooKey_dictionary_storage/Dictionary`）の場所を直接渡す。
//! 元のファイルのテストは 11 件で全部で、Converter 全体が要るものは無かったので、全部移した。

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use kana_kanji_converter::conversion_algorithms::{LatticeNode, LatticeRange};
use kana_kanji_converter::converter_api::KeyboardLanguage;
use kana_kanji_converter::dictionary_management::dicdata_store::{DicdataStore, IndexRange};
use kana_kanji_converter::dictionary_management::dicdata_store_state::DicdataStoreState;
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::input_management::{
    ComposingText, InputStyle, InputStyleManager, InputTableID,
};
use swift_utils::{StringUtils, characters};

fn dictionary_url() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
    )
}

fn with_default_dictionary() -> DicdataStore {
    DicdataStore::new(&dictionary_url(), false)
}

fn sequential_input(composing_text: &mut ComposingText, sequence: &str, input_style: &InputStyle) {
    for c in characters(sequence) {
        composing_text.insert_str_at_cursor_position(c.as_str(), input_style);
    }
}

fn composing(text: &str, input_style: &InputStyle) -> ComposingText {
    let mut c = ComposingText::new(0, Vec::new(), String::new());
    c.insert_str_at_cursor_position(text, input_style);
    c
}

/// `inputRange: (0, c.input.endIndex - 1 ..< c.input.endIndex)`, `surfaceRange: (0, c.convertTarget.count - 1 ..< c.convertTarget.count)`
fn last_ranges(c: &ComposingText) -> (IndexRange, IndexRange) {
    let input_count = c.input().len();
    let surface_count = characters(c.convert_target()).len();
    (
        (0, Some(input_count - 1..input_count)),
        (0, Some(surface_count - 1..surface_count)),
    )
}

fn lookup_last(
    store: &mut DicdataStore,
    c: &ComposingText,
    need_typo_correction: bool,
    state: &mut DicdataStoreState,
) -> Vec<LatticeNode> {
    let (input_range, surface_range) = last_ranges(c);
    store.lookup_dicdata(
        c,
        Some(&input_range),
        Some(&surface_range),
        need_typo_correction,
        state,
    )
}

/// 絶対に変換できるべき候補をここに記述する
///  - 主に「変換できない」と報告のあった候補を追加する
#[test]
fn test_must_words() {
    let mut dicdata_store = with_default_dictionary();
    let must_words = [
        ("アサッテ", "明後日"),
        ("オトトシ", "一昨年"),
        ("ダイヒョウ", "代表"),
        ("ヤマダ", "山田"),
        ("アイロ", "隘路"),
        ("フツカ", "二日"),
        ("フツカ", "2日"),
        ("ガデンインスイ", "我田引水"),
        ("フトウフクツ", "不撓不屈"),
        ("ナンタイ", "軟体"),
        ("ナンジ", "何時"),
        ("ナド", "等"),
        ("アイコウ", "愛好"),
        ("インガ", "因果"),
        ("ウンケイ", "運慶"),
        ("エンセキ", "縁石"),
        ("オンネン", "怨念"),
        ("カイビャク", "開闢"),
        ("ガンゼン", "眼前"),
        ("キトク", "奇特"),
        ("ギョウコ", "凝固"),
        ("クウキョ", "空虚"),
        ("グウワ", "寓話"),
        ("ケイセイ", "形声"),
        ("ゲントウ", "厳冬"),
        ("コウシャク", "講釈"),
        ("ゴリョウ", "御陵"),
        ("サンジュツ", "算術"),
        ("ザイアク", "罪悪"),
        ("ショウシャ", "瀟洒"),
        ("ジョウドウ", "情動"),
        ("スイサイ", "水彩"),
        ("ズイイ", "随意"),
        ("センカイ", "旋回"),
        ("ゼッカ", "舌禍"),
        ("ソツイ", "訴追"),
        ("ゾウゴ", "造語"),
        ("タイコウ", "太閤"),
        ("ダツリン", "脱輪"),
        ("チンコウ", "沈降"),
        ("ツウショウ", "通商"),
        ("テンキュウ", "天球"),
        ("デンシン", "伝心"),
        ("トウキ", "投機"),
        ("ドウモウ", "獰猛"),
        ("ナイシン", "内心"),
        ("ニンショウ", "人称"),
        ("ヌマヅ", "沼津"),
        ("ネンショウ", "燃焼"),
        ("ノウリツ", "能率"),
        ("ハクタイ", "百代"),
        ("バクシン", "驀進"),
        ("パク", "朴"),
        ("ヒショウ", "飛翔"),
        ("ビクウ", "鼻腔"),
        ("ピーシー", "PC"),
        ("フウガ", "風雅"),
        ("ブンジョウ", "分譲"),
        ("プラハノハル", "プラハの春"),
        ("ヘンリョウ", "変量"),
        ("ベイカ", "米価"),
        ("ペキン", "北京"),
        ("ホウトウ", "放蕩"),
        ("ボウダイ", "膨大"),
        ("ポリブクロ", "ポリ袋"),
        ("マッタン", "末端"),
        ("ミジン", "微塵"),
        ("ムソウ", "夢想"),
        ("メンツ", "面子"),
        ("モウコウ", "猛攻"),
        ("ヤクモノ", "約物"),
        ("ユウタイ", "有袋"),
        ("ヨウラン", "揺籃"),
        ("ランショウ", "濫觴"),
        ("リンネ", "輪廻"),
        ("ルイジョウ", "累乗"),
        ("レイラク", "零落"),
        ("ロウジョウ", "楼上"),
        ("ワクセイ", "惑星"),
        ("ヲ", "を"),
    ];
    for (key, word) in must_words {
        let c = composing(key, &InputStyle::Direct);
        let mut state = dicdata_store.prepare_state();
        let result = lookup_last(&mut dicdata_store, &c, false, &mut state);
        // 冗長な書き方だが、こうすることで「どの項目でエラーが発生したのか」がはっきりするため、こう書いている。
        assert_eq!(
            result
                .iter()
                .find(|n| n.data.word == word)
                .map(|n| n.data.word.as_str()),
            Some(word),
            "{key} -> {word}"
        );
    }
}

/// 入っていてはおかしい候補をここに記述する
///  - 主に以前混入していたが取り除いた語を記述する
#[test]
fn test_must_not_words() {
    let mut dicdata_store = with_default_dictionary();
    let must_words = [
        ("タイ", "体."),
        ("アサッテ", "明日"),
        ("チョ", "ちょwww"),
        ("シンコウホウホウ", "進行方向"),
        ("a", "あ"),
        ("\\n", "\n"),
    ];
    for (key, word) in must_words {
        let c = composing(key, &InputStyle::Direct);
        let mut state = dicdata_store.prepare_state();
        // 読み全体の語は無い読みもあるので、先頭の 1 字で終わる語から全体の語までを引く
        let (input_range, surface_range) = last_ranges(&c);
        let ends = |(start, end): IndexRange| (start, end.map(|end| 0..end.end));
        let result = dicdata_store.lookup_dicdata(
            &c,
            Some(&ends(input_range)),
            Some(&ends(surface_range)),
            false,
            &mut state,
        );
        assert!(!result.is_empty(), "{key}: 候補が無い");
        assert!(
            !result
                .iter()
                .any(|n| n.data.word == word && n.data.ruby == key),
            "{key} -> {word}"
        );
    }
}

/// 入力誤りを確実に修正できてほしい語群
#[test]
fn test_must_correct_typo() {
    let mut dicdata_store = with_default_dictionary();
    let must_words = [
        ("タイカクセイ", "大学生"),
        ("シヨック", "ショック"),
        ("キヨクイン", "局員"),
        ("シヨーク", "ジョーク"),
        ("サリカニ", "ザリガニ"),
        ("ノクチヒテヨ", "野口英世"),
        ("オタノフナカ", "織田信長"),
    ];
    for (key, word) in must_words {
        let c = composing(key, &InputStyle::Direct);
        let mut state = dicdata_store.prepare_state();
        let result = lookup_last(&mut dicdata_store, &c, true, &mut state);
        assert_eq!(
            result
                .iter()
                .find(|n| n.data.word == word)
                .map(|n| n.data.word.as_str()),
            Some(word),
            "{key} -> {word}"
        );
    }
}

/// 入力誤りを確実に修正できてほしい語群
#[test]
fn test_must_correct_typo_roman2kana() {
    let mut dicdata_store = with_default_dictionary();
    let must_words = [("tskamatsu", "高松"), ("kitsmura", "北村")];
    for (key, word) in must_words {
        let c = composing(key, &InputStyle::Roman2Kana);
        let mut state = dicdata_store.prepare_state();
        let result = lookup_last(&mut dicdata_store, &c, true, &mut state);
        assert_eq!(
            result
                .iter()
                .find(|n| n.data.word == word)
                .map(|n| n.data.word.as_str()),
            Some(word),
            "{key} -> {word}"
        );
    }
}

fn contains_word(result: &[LatticeNode], word: &str) -> bool {
    result.iter().any(|n| n.data.word == word)
}

#[test]
fn test_lookup_dicdata() {
    let mut dicdata_store = with_default_dictionary();
    {
        let c = composing("ヘンカン", &InputStyle::Roman2Kana);
        let mut state = dicdata_store.prepare_state();
        let result =
            dicdata_store.lookup_dicdata(&c, Some(&(0, Some(2..4))), None, true, &mut state);
        assert!(!contains_word(&result, "変"));
        assert!(contains_word(&result, "変化"));
        assert!(contains_word(&result, "変換"));
    }
    {
        let c = composing("ヘンカン", &InputStyle::Roman2Kana);
        let mut state = dicdata_store.prepare_state();
        let result =
            dicdata_store.lookup_dicdata(&c, Some(&(0, Some(0..4))), None, true, &mut state);
        assert!(contains_word(&result, "変"));
        assert!(contains_word(&result, "変化"));
        assert!(contains_word(&result, "変換"));
    }
    {
        let c = composing("ツカッ", &InputStyle::Roman2Kana);
        let mut state = dicdata_store.prepare_state();
        let result =
            dicdata_store.lookup_dicdata(&c, Some(&(0, Some(2..3))), None, true, &mut state);
        assert!(contains_word(&result, "使っ"));
    }
    {
        let c = composing("ツカッt", &InputStyle::Roman2Kana);
        let mut state = dicdata_store.prepare_state();
        let result =
            dicdata_store.lookup_dicdata(&c, Some(&(0, Some(2..4))), None, true, &mut state);
        assert!(contains_word(&result, "使っ"));
    }
    {
        let mut c = ComposingText::new(0, Vec::new(), String::new());
        sequential_input(&mut c, "tukatt", &InputStyle::Roman2Kana);
        let mut state = dicdata_store.prepare_state();
        let result =
            dicdata_store.lookup_dicdata(&c, Some(&(0, Some(4..6))), None, true, &mut state);
        assert!(!contains_word(&result, "使っ"));
    }
    {
        let mut c = ComposingText::new(0, Vec::new(), String::new());
        sequential_input(&mut c, "tukatt", &InputStyle::Roman2Kana);
        let mut state = dicdata_store.prepare_state();
        let result = dicdata_store.lookup_dicdata(&c, None, Some(&(0, None)), true, &mut state);
        assert!(contains_word(&result, "使っ"));
    }
}

#[test]
fn test_wise_dicdata() {
    let dicdata_store = with_default_dictionary();
    {
        let c = composing("999999999999", &InputStyle::Roman2Kana);
        let result = dicdata_store.get_wise_dicdata(
            c.convert_target(),
            0..12,
            &characters(&c.convert_target().to_katakana()),
            KeyboardLanguage::JaJP,
        );
        assert!(result.iter().any(|d| d.word == "999999999999"));
        assert!(
            result
                .iter()
                .any(|d| d.word == "九千九百九十九億九千九百九十九万九千九百九十九")
        );
    }
}

fn dynamic_element(word: &str, ruby: &str, value: f32) -> DicdataElement {
    DicdataElement::new(
        word,
        ruby,
        CIDData::固有名詞.cid(),
        CIDData::固有名詞.cid(),
        MIDData::一般.mid(),
        value,
        0.0,
        DicdataElementMetadata::EMPTY,
    )
}

#[test]
fn test_dynamic_user_dict() {
    let mut dicdata_store = with_default_dictionary();

    // 動的ユーザ辞書を設定
    let test_dynamic_user_dict = vec![
        dynamic_element("テスト単語", "テストタンゴ", -10.0),
        dynamic_element("カスタム変換", "カスタムヘンカン", -12.0),
        dynamic_element("動的辞書", "ドウテキジショ", -11.0),
    ];
    let mut state = dicdata_store.prepare_state();
    state.import_dynamic_user_dictionary(test_dynamic_user_dict, Vec::new());

    // 完全一致テスト
    {
        let result = DicdataStore::get_match_dynamic_user_dict("テストタンゴ", &state);
        assert_eq!(result.len(), 1);
        assert_eq!(result.first().map(|d| d.word.as_str()), Some("テスト単語"));
        assert_eq!(
            result.first().map(|d| d.ruby.as_str()),
            Some("テストタンゴ")
        );
    }

    // 前方一致テスト
    {
        let result = DicdataStore::get_prefix_match_dynamic_user_dict("カスタム", &state);
        assert_eq!(result.len(), 1);
        assert_eq!(
            result.first().map(|d| d.word.as_str()),
            Some("カスタム変換")
        );
        assert_eq!(
            result.first().map(|d| d.ruby.as_str()),
            Some("カスタムヘンカン")
        );
    }

    // 変換動作テスト
    {
        let c = composing("テストタンゴ", &InputStyle::Direct);
        let result = lookup_last(&mut dicdata_store, &c, false, &mut state);
        assert!(contains_word(&result, "テスト単語"));
    }

    // 複数の動的ユーザ辞書エントリの変換テスト
    {
        let c = composing("ドウテキジショ", &InputStyle::Direct);
        let result = lookup_last(&mut dicdata_store, &c, false, &mut state);
        assert!(contains_word(&result, "動的辞書"));
    }

    // 存在しないエントリのテスト
    {
        let result = DicdataStore::get_match_dynamic_user_dict("ソンザイシナイ", &state);
        assert_eq!(result.len(), 0);
    }
}

#[test]
fn test_dynamic_user_shortcuts() {
    let mut dicdata_store = with_default_dictionary();
    let dynamic_shortcuts = vec![DicdataElement::with_cid(
        "変換ショートカット",
        "ヘンカンショートカット",
        CIDData::固有名詞.cid(),
        MIDData::一般.mid(),
        -6.0,
        0.0,
        DicdataElementMetadata::EMPTY,
    )];
    let mut state = dicdata_store.prepare_state();
    state.import_dynamic_user_dictionary(Vec::new(), dynamic_shortcuts);

    let results = dicdata_store
        .get_perfect_matched_user_shortcuts_dicdata("ヘンカンショートカット", &mut state);
    assert_eq!(results.len(), 1);
    assert_eq!(
        results.first().map(|d| d.word.as_str()),
        Some("変換ショートカット")
    );
    assert!(results.first().is_some_and(|d| {
        d.metadata
            .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY)
    }));
}

#[test]
fn test_dynamic_user_dict_with_conversion() {
    let mut dicdata_store = with_default_dictionary();

    // 動的ユーザ辞書を設定
    let test_dynamic_user_dict = vec![
        dynamic_element("テストワード", "テストワード", -8.0),
        dynamic_element("特殊読み", "トクシュヨミ", -9.0),
    ];
    let mut state = dicdata_store.prepare_state();
    state.import_dynamic_user_dictionary(test_dynamic_user_dict, Vec::new());

    // ローマ字入力での変換テスト
    {
        let mut c = ComposingText::new(0, Vec::new(), String::new());
        sequential_input(&mut c, "tesutowaーdo", &InputStyle::Roman2Kana);
        let result = lookup_last(&mut dicdata_store, &c, false, &mut state);
        assert!(contains_word(&result, "テストワード"));
        assert_eq!(
            result
                .iter()
                .find(|n| n.data.word == "テストワード")
                .map(|n| n.range),
            Some(LatticeRange::Surface { from: 0, to: 6 })
        );
    }

    // 動的ユーザ辞書の単語が通常の辞書よりも優先されることのテスト
    {
        let c = composing("トクシュヨミ", &InputStyle::Direct);
        let result = lookup_last(&mut dicdata_store, &c, false, &mut state);
        let dynamic_user_dict_result = result.iter().find(|n| n.data.word == "特殊読み");
        assert!(dynamic_user_dict_result.is_some());
        assert_eq!(
            dynamic_user_dict_result.map(|n| n.data.metadata),
            Some(DicdataElementMetadata::IS_FROM_USER_DICTIONARY)
        );
    }
}

#[test]
fn test_dynamic_user_dict_word_longer_than_dictionary_prefixes() {
    let mut dicdata_store = with_default_dictionary();
    // 辞書の前方一致はキリタニ（桐谷）までで、その先に読みが続く単語
    let mut state = dicdata_store.prepare_state();
    state.import_dynamic_user_dictionary(
        vec![dynamic_element("桐谷奏", "キリタニカナデ", -5.0)],
        Vec::new(),
    );

    // 終端を指定しない検索（Zenzaiのようにラティスを一括で構築する場合）でも見つかることのテスト
    let c = composing("キリタニカナデサン", &InputStyle::Direct);
    let result =
        dicdata_store.lookup_dicdata(&c, Some(&(0, None)), Some(&(0, None)), false, &mut state);
    assert!(contains_word(&result, "桐谷奏"));
}

#[test]
fn test_possible_nexts() {
    let table = InputStyleManager::shared().table(&InputTableID::DefaultRomanToKana);
    let set = |key: &str| -> HashSet<String> {
        table
            .possible_nexts(key)
            .unwrap_or_default()
            .iter()
            .cloned()
            .collect()
    };
    let expected =
        |items: &[&str]| -> HashSet<String> { items.iter().map(|s| (*s).to_string()).collect() };
    assert_eq!(
        set("f"),
        expected(&[
            "ファ", "フィ", "フ", "フェ", "フォ", "フャ", "フュ", "フョ", "フゥ", "ッf"
        ])
    );
    assert_eq!(set("xy"), expected(&["ャ", "ョ", "ュ"]));
    assert!(table.possible_nexts("").unwrap_or_default().is_empty());
}
