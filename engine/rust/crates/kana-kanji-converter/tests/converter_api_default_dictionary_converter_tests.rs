//! `Tests/KanaKanjiConverterModuleWithDefaultDictionaryTests/ConverterTests/ConverterTests.swift` の移植（16 件）。期待値は元のまま。
//!
//! 元の `KanaKanjiConverter.withDefaultDictionary()` は標準辞書の場所を直接渡して再現する。
//! `testMozcEvaluationData` は元が macOS/iOS 系限定（`#if os(macOS) || ...`）で、ネットワークから評価データを取るため移していない。
//! `MozcCommand` は `converter_api_mozc_command_tests.rs` にある。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use std::path::{Path, PathBuf};

use kana_kanji_converter::converter_api::convert_request_options::TypoCorrectionMode;
use kana_kanji_converter::converter_api::convert_request_options::ZenzaiMode;
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::{
    ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::{
    ComposingText, InputElement, InputPiece, InputStyle, InputStyleManager, InputTable,
    InputTableID, KeyElement, ValueElement,
};
use swift_utils::{Character, characters};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn with_default_dictionary() -> KanaKanjiConverter {
    let url: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
    );
    KanaKanjiConverter::with_dictionary_url(&url, false)
}

fn sequential_input(composing_text: &mut ComposingText, sequence: &str, input_style: &InputStyle) {
    for c in characters(sequence) {
        composing_text.insert_str_at_cursor_position(c.as_str(), input_style);
    }
}

fn request_options(need_typo_correction: bool) -> ConvertRequestOptions {
    let typo_mode = if need_typo_correction {
        TypoCorrectionMode::Enabled
    } else {
        TypoCorrectionMode::Disabled
    };
    ConvertRequestOptions::new(
        10,
        PredictionMode::Disabled,
        PredictionMode::Disabled,
        KeyboardLanguage::JaJP,
        true,
        false,
        false,
        LearningType::Nothing,
        0,
        false,
        PathBuf::new(),
        PathBuf::new(),
        TextReplacer::empty(),
        Some(Vec::new()),
        ZenzaiMode::off(),
        false,
        false,
        typo_mode,
        None,
    )
}

fn separator(style: &InputStyle) -> Vec<InputElement> {
    vec![InputElement::new(
        InputPiece::CompositionSeparator,
        style.clone(),
    )]
}

fn first_text(
    converter: &mut KanaKanjiConverter,
    c: &ComposingText,
    options: &ConvertRequestOptions,
) -> Option<String> {
    converter
        .request_candidates(c, options)
        .main_results
        .first()
        .map(|candidate| candidate.text.clone())
}

fn texts(
    converter: &mut KanaKanjiConverter,
    c: &ComposingText,
    options: &ConvertRequestOptions,
) -> Vec<String> {
    converter
        .request_candidates(c, options)
        .main_results
        .into_iter()
        .map(|candidate| candidate.text)
        .collect()
}

const LONG_KANA: &str = "ようしょうきからてにすすいえいやきゅうしょうりんじけんぽうなどさまざまなすぽーつをけいけんしながらそだちしょうがっこうじだいはろさんぜるすきんこうにたいざいしておりごるふやてにすをならっていた";
const LONG_EXPECT: &str = "幼少期からテニス水泳野球少林寺拳法など様々なスポーツを経験しながら育ち小学校時代はロサンゼルス近郊に滞在しておりゴルフやテニスを習っていた";
const LONG_ROMAN: &str = "youshoukikaratenisusuieiyakyuushourinjikenpounadosamazamanasupoーtuwokeikennsinagarasodatishougakkouzidaiharosanzerusukinkounitaizaisiteorigoruhuyatenisuwonaratteita";

fn s(value: &str) -> Option<String> {
    Some(value.to_owned())
}

#[test]
fn test_full_conversion() {
    {
        let mut converter = with_default_dictionary();
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position(
            "あずーきーはしんじだいのきーぼーどあぷりです",
            &InputStyle::Direct,
        );
        assert_eq!(
            first_text(&mut converter, &c, &request_options(false)),
            s("azooKeyは新時代のキーボードアプリです")
        );
    }
    {
        let mut converter = with_default_dictionary();
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position(LONG_KANA, &InputStyle::Direct);
        assert_eq!(
            first_text(&mut converter, &c, &request_options(false)),
            s(LONG_EXPECT)
        );
    }
}

#[test]
fn test_roman2_kana_full_conversion() {
    for need_typo_correction in [true, false] {
        {
            let mut converter = with_default_dictionary();
            let mut c = ComposingText::default();
            c.insert_str_at_cursor_position(
                "azuーkiーhasinjidainokiーboーdoapuridesu",
                &InputStyle::Roman2Kana,
            );
            assert_eq!(
                first_text(&mut converter, &c, &request_options(need_typo_correction)),
                s("azooKeyは新時代のキーボードアプリです")
            );
        }
        {
            let mut converter = with_default_dictionary();
            let mut c = ComposingText::default();
            c.insert_str_at_cursor_position(LONG_ROMAN, &InputStyle::Roman2Kana);
            assert_eq!(
                first_text(&mut converter, &c, &request_options(need_typo_correction)),
                s(LONG_EXPECT)
            );
        }
    }
}

#[test]
fn test_azik_full_conversion() {
    let azik = InputStyle::Mapped(InputTableID::DefaultAZIK);
    for need_typo_correction in [true, false] {
        {
            let mut converter = with_default_dictionary();
            let mut c = ComposingText::default();
            // ： -> ー, sk -> しん, dq → だい, kf -> き, ds: です
            c.insert_str_at_cursor_position("azu：ki：haskzidqnokf：bo：doapurids", &azik);
            assert_eq!(
                c.convert_target(),
                "あずーきーはしんじだいのきーぼーどあぷりです"
            );
            assert_eq!(
                first_text(&mut converter, &c, &request_options(need_typo_correction)),
                s("azooKeyは新時代のキーボードアプリです")
            );
        }
        {
            let mut converter = with_default_dictionary();
            let mut c = ComposingText::default();
            // yp -> よう, xp -> しょう, kf -> き, kr -> から, kyh -> きゅう, rk -> りん, kd -> けん, pp -> ぽう, ： -> ー, kw -> けい, gr -> がら, ； -> っ, kp -> こう, dq -> だい, sz -> さん, kk -> きん, tq -> たい, zq -> ざい, tw -> てい
            c.insert_str_at_cursor_position("ypxpkfkrtenisusuieiyakyhxprkzikdppnadosamazamanasupo：tuwokwkdsinagrsodatixpga；kpzidqharoszzerusukkkpnitqzqsiteorigoruhuyatenisuwonara；twta", &azik);
            assert_eq!(c.convert_target(), LONG_KANA);
            assert_eq!(
                first_text(&mut converter, &c, &request_options(need_typo_correction)),
                s(LONG_EXPECT)
            );
        }
    }
}

// 1文字ずつ変換する
#[test]
fn test_gradual_conversion() {
    let mut converter = with_default_dictionary();
    let mut c = ComposingText::default();
    let text = LONG_KANA;
    let total = characters(text).len();
    for ch in characters(text) {
        c.insert_str_at_cursor_position(ch.as_str(), &InputStyle::Direct);
        let results = first_text(&mut converter, &c, &request_options(false));
        if c.input().len() == total {
            assert_eq!(results, s(LONG_EXPECT));
        }
    }
}

// 1文字ずつ変換する
#[test]
fn test_roman2_kana_gradual_conversion() {
    let mut converter = with_default_dictionary();
    let mut c = ComposingText::default();
    let text = LONG_ROMAN;
    // 許容される変換結果
    let possibles = [
        "幼少期からテニス水泳野球少林寺拳法など様々なスポーツを経験しながら育ち小学校時代はロサンゼルス近郊に滞在しておりゴルフやテニスを習っていた",
        "幼少期からテニス水泳野球少林寺拳法など様々なスポーツを経験しながら育ち小学校時代はロサンゼルス近郊に滞在しておりゴルフやテニスをならっていた",
    ];
    let total = characters(text).len();
    for ch in characters(text) {
        c.insert_str_at_cursor_position(ch.as_str(), &InputStyle::Roman2Kana);
        let results = texts(&mut converter, &c, &request_options(false));
        if c.input().len() == total {
            let first = results.first().expect("first result");
            assert!(possibles.contains(&first.as_str()));
        }
    }
}

// 2,3文字ずつ変換する
#[test]
fn test_semi_gradual_conversion() {
    let mut converter = with_default_dictionary();
    let mut c = ComposingText::default();
    let chars = characters(LONG_KANA);
    let mut left_index = 0_usize;
    // Swift の `Int.random(in: 1 ... 5)` の代わりの擬似乱数（結果は乱数に依存しない）
    let mut state: u64 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0x9E37_79B9_7F4A_7C15, |d| u64::from(d.subsec_nanos()) | 1);

    // ランダムに1~5文字ずつ追加していく
    while left_index != chars.len() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let count = usize::try_from(state % 5).unwrap_or(0) + 1;
        let right_index = (left_index + count).min(chars.len());
        let prefix: String = chars
            .iter()
            .skip(left_index)
            .take(right_index - left_index)
            .map(Character::as_str)
            .collect();
        c.insert_str_at_cursor_position(&prefix, &InputStyle::Direct);
        let results = first_text(&mut converter, &c, &request_options(false));
        left_index = right_index;
        if right_index == chars.len() {
            assert_eq!(results, s(LONG_EXPECT));
        }
    }
}

// memo: このケースで単漢字変換などの結果が得られない問題があった
#[test]
fn test_kimi_and_then_delete() {
    let mut converter = with_default_dictionary();
    let mut c = ComposingText::default();
    let text = "kimi";
    // 許容される変換結果
    let possibles = ["君", "気味", "黄身"];
    for ch in characters(text) {
        c.insert_str_at_cursor_position(ch.as_str(), &InputStyle::Roman2Kana);
        let results = texts(&mut converter, &c, &request_options(false));
        if c.input().len() == characters(text).len() {
            let first = results.first().expect("first result");
            assert!(possibles.contains(&first.as_str()));
        }
    }
    // 1文字削除
    c.delete_backward_from_cursor_position(1);
    let results = texts(&mut converter, &c, &request_options(false));
    assert!(results.iter().any(|t| t == "黄"));
}

// memo: このケースでfatalErrorが発生する不具合が生じることがあった
#[test]
fn test_itta_and_then_delete() {
    let mut converter = with_default_dictionary();
    let mut c = ComposingText::default();
    let text = "itta";
    // 許容される変換結果
    let possibles = ["いった", "行った", "言った"];
    for ch in characters(text) {
        c.insert_str_at_cursor_position(ch.as_str(), &InputStyle::Roman2Kana);
        let results = texts(&mut converter, &c, &request_options(false));
        if c.input().len() == characters(text).len() {
            let first = results.first().expect("first result");
            assert!(possibles.contains(&first.as_str()));
        }
    }
    // 1文字削除
    c.delete_backward_from_cursor_position(1);
    let results = texts(&mut converter, &c, &request_options(false));
    assert!(results.iter().any(|t| t == "言っ"));
}

// 1文字ずつ入力するが、時折削除を行う
// memo: 内部実装としてはdeleted_last_nのテストを意図している
#[test]
fn test_gradual_conversion_with_delete() {
    let mut converter = with_default_dictionary();
    let mut c = ComposingText::default();
    let text = characters(LONG_KANA);
    let delete_indices: [usize; 33] = [
        1, 4, 8, 10, 15, 18, 20, 21, 23, 25, 26, 28, 29, 33, 34, 37, 39, 40, 42, 44, 45, 49, 51,
        54, 58, 60, 62, 64, 67, 69, 70, 75, 80,
    ];
    for (i, ch) in text.iter().enumerate() {
        c.insert_str_at_cursor_position(ch.as_str(), &InputStyle::Direct);
        let results = first_text(&mut converter, &c, &request_options(false));
        if delete_indices.contains(&i) {
            let count = i % 3 + 1;
            c.delete_backward_from_cursor_position(isize::try_from(count).expect("count"));
            let _ = converter.request_candidates(&c, &request_options(false));

            let reinserted: String = text
                .iter()
                .skip(i + 1 - count)
                .take(count)
                .map(Character::as_str)
                .collect();
            c.insert_str_at_cursor_position(&reinserted, &InputStyle::Direct);
            let _ = converter.request_candidates(&c, &request_options(false));
        }
        if c.input().len() == text.len() {
            assert_eq!(results, s(LONG_EXPECT));
        }
    }
}

#[test]
fn test_delete_conversion_performance() {
    let mut converter = with_default_dictionary();
    let mut c = ComposingText::default();
    {
        c.insert_str_at_cursor_position(LONG_KANA, &InputStyle::Direct);
        assert_eq!(
            first_text(&mut converter, &c, &request_options(false)),
            s(LONG_EXPECT)
        );
    }
    while !c.is_empty() {
        c.delete_backward_from_cursor_position(1);
        let _ = converter.request_candidates(&c, &request_options(false));
    }
    assert!(c.is_empty());
}

#[test]
fn test_trailing_n_and_end_of_text_behavior() {
    let roman = InputStyle::Roman2Kana;
    {
        let mut converter = with_default_dictionary();
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("kekkon", &roman);
        c.insert_at_cursor_position(separator(&roman));
        assert_eq!(
            first_text(&mut converter, &c, &request_options(false)),
            s("結婚")
        );
    }
    {
        let mut converter = with_default_dictionary();
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("kekko", &roman);
        let _ = converter.request_candidates(&c, &request_options(false));
        c.insert_str_at_cursor_position("n", &roman);
        c.insert_at_cursor_position(separator(&roman));
        assert_eq!(
            first_text(&mut converter, &c, &request_options(false)),
            s("結婚")
        );
    }
    {
        let mut converter = with_default_dictionary();
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("kekkon", &roman);
        let _ = converter.request_candidates(&c, &request_options(false));
        c.insert_at_cursor_position(separator(&roman));
        assert_eq!(
            first_text(&mut converter, &c, &request_options(false)),
            s("結婚")
        );
    }
    {
        let mut converter = with_default_dictionary();
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("aiueo", &roman);
        let _ = converter.request_candidates(&c, &request_options(false));
        c.insert_at_cursor_position(separator(&roman));
        assert_eq!(
            first_text(&mut converter, &c, &request_options(false)),
            s("あいうえお")
        );
    }
    {
        let mut converter = with_default_dictionary();
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("an", &roman);
        let _ = converter.request_candidates(&c, &request_options(false));
        c.insert_at_cursor_position(separator(&roman));
        let _ = converter.request_candidates(&c, &request_options(false));
        c.insert_str_at_cursor_position("ka", &roman);
        let _ = converter.request_candidates(&c, &request_options(false));
        c.insert_at_cursor_position(separator(&roman));
        assert_eq!(
            first_text(&mut converter, &c, &request_options(false)),
            s("安価")
        );
    }
    {
        let mut converter = with_default_dictionary();
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position("shain", &roman);
        let _ = converter.request_candidates(&c, &request_options(false));
        for _ in 0..7 {
            c.insert_at_cursor_position(separator(&roman));
            let _ = converter.request_candidates(&c, &request_options(false));
        }
        c.insert_at_cursor_position(separator(&roman));
        assert_eq!(
            first_text(&mut converter, &c, &request_options(false)),
            s("社員")
        );
    }
}

#[test]
fn test_input_table_edge_cases() -> TestResult {
    let mut converter = with_default_dictionary();
    let piece = |c: &str| -> Result<KeyElement, Box<dyn std::error::Error>> {
        Ok(KeyElement::Piece(InputPiece::Character(
            Character::new(c).ok_or("character")?,
        )))
    };
    let table = InputTable::from_pairs([
        (vec![piece("k")?, piece("i")?], vec![]),
        (
            vec![piece("a")?],
            vec![ValueElement::Character(
                Character::new("あ").ok_or("character")?,
            )],
        ),
    ])?;
    InputStyleManager::register_input_style(table, "test");
    let style = InputStyle::Mapped(InputTableID::TableName("test".to_owned()));
    let mut c = ComposingText::default();
    sequential_input(&mut c, "ki", &style);
    assert_eq!(c.convert_target(), "");
    assert_eq!(c.input().len(), 2);
    {
        let results = texts(&mut converter, &c, &request_options(false));
        assert!(results.is_empty());
    }
    sequential_input(&mut c, "a", &style);
    {
        let results = texts(&mut converter, &c, &request_options(false));
        assert!(results.iter().any(|t| t == "あ"));
    }
    Ok(())
}

type Case = (&'static str, &'static str);

fn run_cases(cases: &[Case], input_style: &InputStyle, options: &ConvertRequestOptions) {
    // full input
    for (input, expect) in cases {
        let mut converter = with_default_dictionary();
        let mut c = ComposingText::default();
        sequential_input(&mut c, input, input_style);
        assert_eq!(first_text(&mut converter, &c, options), s(expect));
    }
    // gradual input
    for (input, expect) in cases {
        let mut converter = with_default_dictionary();
        let mut c = ComposingText::default();
        let total = characters(input).len();
        for ch in characters(input) {
            c.insert_str_at_cursor_position(ch.as_str(), input_style);
            let results = first_text(&mut converter, &c, options);
            if c.input().len() == total {
                assert_eq!(results, s(expect));
            }
        }
    }
}

// 必ず正解すべきテストケース
#[test]
fn test_must_cases() {
    // ダイレクト入力
    {
        let cases: [Case; 6] = [
            ("つかっている", "使っている"),
            ("しんだどうぶつ", "死んだ動物"),
            ("けいさん", "計算"),
            ("azooKeyをつかう", "azooKeyを使う"),
            ("じどうAIそうじゅう。", "自動AI操縦。"),
            ("1234567890123456789012", "1234567890123456789012"),
        ];
        let mut options = request_options(false);
        options.require_japanese_prediction = PredictionMode::Disabled;
        run_cases(&cases, &InputStyle::Direct, &options);
    }
    // ローマ字入力
    {
        let cases: [Case; 3] = [
            ("tukatteiru", "使っている"),
            ("sindadoubutu", "死んだ動物"),
            ("keisann", "計算"),
        ];
        let mut options = request_options(false);
        options.require_japanese_prediction = PredictionMode::Disabled;
        run_cases(&cases, &InputStyle::Roman2Kana, &options);
    }
    // typo訂正アリ
    {
        let cases: [Case; 3] = [
            ("たいかくせい", "大学生"),
            ("きみのことかすき", "君のことが好き"),
            ("おへんとうをもつていく", "お弁当を持っていく"),
        ];
        let mut options = request_options(true);
        options.require_japanese_prediction = PredictionMode::Disabled;
        run_cases(&cases, &InputStyle::Direct, &options);
    }
}

fn accuracy_run(name: &str, cases: &[(&str, &[&str])], disable_japanese_prediction: bool) {
    let mut score = 0.0_f64;
    for (input, expect) in cases {
        let mut converter = with_default_dictionary();
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position(input, &InputStyle::Direct);
        let mut options = request_options(false);
        if disable_japanese_prediction {
            options.require_japanese_prediction = PredictionMode::Disabled;
        }
        let results = texts(&mut converter, &c, &options);
        let first = results.first().expect("main result 0");
        if expect.contains(&first.as_str()) {
            score += 1.0;
        } else if results.len() > 1 && results.get(1).is_some_and(|t| expect.contains(&t.as_str()))
        {
            score += 0.5;
        } else {
            println!(
                "{name} Failure: input {input}, expect {}, result: {}",
                expect.join(" | "),
                results
                    .iter()
                    .take(5)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    #[expect(clippy::cast_precision_loss, reason = "件数は小さい")]
    let accuracy = score / cases.len() as f64;
    println!(
        "{name} Result: accuracy {accuracy}, score {score}, count {}",
        cases.len()
    );
    assert!(accuracy > 0.7); // 0.7 < acuracy
}

const ACCURACY_CASES: &[(&str, &[&str])] = &[
    ("3がつ8にち", &["3月8日"]),
    ("いっていのわりあい", &["一定の割合"]),
    ("あいふぉんをこうにゅうする", &["iPhoneを購入する"]),
    ("それはくさ", &["それは草"]),
    ("おにんぎょうさんみたいだね", &["お人形さんみたいだね"]),
    (
        "にほんごぶんぽうのけいしきりろん",
        &["日本語文法の形式理論"],
    ),
    (
        "ぷらすちっくをさくげんするひつようがある",
        &["プラスチックを削減する必要がある"],
    ),
    ("きりんさんがすきです", &["キリンさんが好きです"]),
    (
        "しんらばんしょうをすべるかみとなる",
        &["森羅万象を統べる神となる"],
    ),
    ("よねづけんしのしんきょく", &["米津玄師の新曲"]),
    ("へいろをけんしゅつするもんだい", &["閉路を検出する問題"]),
    ("それなすぎる", &["それなすぎる"]),
    ("きたねえんだよやりかたが", &["汚ねえんだよやり方が"]),
    (
        "なにわらってんだよ",
        &["何笑ってんだよ", "なに笑ってんだよ"],
    ),
    ("えもみがふかい", &["エモみが深い"]),
    ("とうごてきかなかんじへんかん", &["統語的かな漢字変換"]),
    (
        "あなたとふたりでいきをしていたい",
        &["あなたとふたりで息をしていたい"],
    ),
    ("こんごきをつけます", &["今後気をつけます"]),
    (
        "ごめいわくをおかけしてもうしわけありません",
        &["ご迷惑をおかけして申し訳ありません"],
    ),
    (
        "どうぞよろしくおねがいいたします",
        &["どうぞよろしくお願いいたします"],
    ),
    (
        "らいぶへんかんでにゅうりょくがかいてきです",
        &["ライブ変換で入力が快適です"],
    ),
    (
        "にんちかがくがえがきだすにんげんのすがた",
        &["認知科学が描き出す人間の姿"],
    ),
    ("せいしゃいんになりました", &["正社員になりました"]),
    ("しけんにでないえいたんご", &["試験に出ない英単語"]),
    ("あかるくげんきなせいかつ", &["明るく元気な生活"]),
    ("はるがきたのでかふんがつらい", &["春が来たので花粉が辛い"]),
    (
        "しょうぼうたいがひっしにかじをしょうかした",
        &["消防隊が必死に火事を消火した"],
    ),
    (
        "たけとりものがたりはにほんのこてんぶんがくです",
        &["竹取物語は日本の古典文学です"],
    ),
    (
        "よとうもやとうもでぃすればちゅうりつ",
        &["与党も野党もディスれば中立"],
    ),
    ("だいすきなえしさん", &["大好きな絵師さん"]),
    (
        "ぱいそんでかかれたそーすこーど",
        &["Pythonで書かれたソースコード"],
    ),
    ("SwiftでつくったApp", &["Swiftで作ったApp"]),
    ("かんじょうなんてむだなもん", &["感情なんて無駄なもん"]),
    ("ひびをすごす", &["日々を過ごす"]),
    ("あたらしいほんをかった", &["新しい本を買った"]),
    ("かれのはなしはおもしろい", &["彼の話は面白い"]),
    ("ろーかるでうごかす", &["ローカルで動かす"]),
    (
        "よのなかにひつようなのはてすうりょうぜろのでんしけっさい",
        &["世の中に必要なのは手数料ゼロの電子決済"],
    ),
    ("こんしゅうはとてもそーしゃる", &["今週はとてもソーシャル"]),
    ("でかすぎるそーすこーど", &["デカすぎるソースコード"]),
    ("らちがあかないんだよね", &["埒が明かないんだよね"]),
    (
        "まいなんばーかーどでじゅうみんひょうだせてべんり",
        &["マイナンバーカードで住民票出せて便利"],
    ),
    ("でじたるかなんですか", &["デジタル化なんですか"]),
    (
        "じぶんのひとつしたのせだいがゆうしゅうすぎる",
        &["自分の一つ下の世代が優秀すぎる"],
    ),
    (
        "みんなしごととごらくとべんきょうをぜんぶやってる",
        &["みんな仕事と娯楽と勉強を全部やってる"],
    ),
    ("ばいようにくたべてみたいね", &["培養肉食べてみたいね"]),
    ("おどらされははらすめんと", &["踊らされはハラスメント"]),
    (
        "じんじょうならびょういんにいくれべるのいたみ",
        &["尋常なら病院に行くレベルの痛み"],
    ),
    (
        "ろぐいんぼーなすてきなしくみがきらい",
        &["ログインボーナス的な仕組みが嫌い"],
    ),
    ("かいにいくのはおまえね", &["買いに行くのはお前ね"]),
];

const VERBAL_CASES: &[(&str, &[&str])] = &[
    (
        "うわああああ、まじか",
        &["うわああああ、マジか", "うわああああ、まじか"],
    ),
    ("は？", &["は？"]),
    ("おまえなんなん", &["お前なんなん"]),
    ("めっちゃくさ", &["めっちゃ草"]),
    ("はやってんだなぁやっぱり", &["流行ってんだなぁやっぱり"]),
    ("そっちかぁ", &["そっちかぁ"]),
    ("かみすぎます…！", &["神すぎます…！"]),
    ("うおー、りかいした", &["うおー、理解した"]),
    ("あ、なるほど", &["あ、なるほど"]),
    ("あらま", &["あらま"]),
    ("さすがやな…", &["流石やな…"]),
    ("のれないんでしょうね。", &["乗れないんでしょうね。"]),
    (
        "おつかれさまですわら",
        &["お疲れ様です笑", "おつかれさまです笑"],
    ),
    ("よううれたのぉわらわら", &["よう売れたのぉ笑笑"]),
    ("わーそれはもう", &["わーそれはもう"]),
    ("よねんまえやで？？", &["4年前やで？？", "四年前やで？？"]),
    (
        "おうしょうもいいなぁ",
        &["王将もいいなぁ", "王将も良いなぁ"],
    ),
    ("それなすぎる", &["それなすぎる"]),
    ("じじつなんでしゃーないです", &["事実なんでしゃーないです"]),
    (
        "がんばりまーーーす！",
        &["がんばりまーーーす！", "頑張りまーーーす！"],
    ),
    ("うるさいよな", &["うるさいよな"]),
    ("ほんとどゆことわらわら", &["ほんとどゆこと笑笑"]),
];

const MEANING_CASES: &[(&str, &str)] = &[
    ("しょうぼう、しょうか、ほのお", "消防、消火、炎"),
    ("いえき、しょうか、こうそ", "胃液、消化、酵素"),
    ("さいばん、こうそ、さいこうさい", "裁判、控訴、最高裁"),
    ("すいみん、こうそ、けんこう", "睡眠、酵素、健康"),
    ("かたち、こうし、もよう", "形、格子、模様"),
    ("そりゅうし、こうし、げんし", "素粒子、光子、原子"),
    ("せんせい、こうし、じゅぎょう", "先生、講師、授業"),
    ("けんり、こうし、ぎむ", "権利、行使、義務"),
    ("じこ、しぼう、てんごく", "事故、死亡、天国"),
    ("とくほ、しぼう、ねんしょう", "トクホ、脂肪、燃焼"),
    ("おんしゃ、しぼう、だいがく", "御社、志望、大学"),
    ("しょくぶつ、しゅし、かふん", "植物、種子、花粉"),
    ("ぎろん、しゅし、ろんてん", "議論、趣旨、論点"),
    ("しんたい、しゅし、てさき", "身体、手指、手先"),
    ("とくしゃ、おんしゃ、しけい", "特赦、恩赦、死刑"),
    ("かんじ、おんしゃ、ぶっきょう", "漢字、音写、仏教"),
    ("しゅうでん、きしゃ、ていしゃ", "終電、汽車、停車"),
    ("はっぴょう、きしゃ、しつもん", "発表、記者、質問"),
    ("がくぶ、しゅうし、はかせ", "学部、修士、博士"),
    ("にゅうきん、しゅうし、かくにん", "入金、収支、確認"),
    ("じかん、しゅうし、ふそく", "時間、終始、不足"),
    ("ないかく、しじ、ていめい", "内閣、支持、低迷"),
    ("じょうし、しじ、ぶか", "上司、指示、部下"),
    ("てんこう、きしょう、じょうほう", "天候、気象、情報"),
    ("かれ、きしょう、りょうこう", "彼、気性、良好"),
    ("れあめたる、きしょう、じゅうよう", "レアメタル、希少、重要"),
    ("あさ、きしょう、しっぱい", "朝、起床、失敗"),
    ("かみ、へんざい、ばんぶつ", "神、遍在、万物"),
    ("とみ、へんざい、けいざい", "富、偏在、経済"),
    ("おうよう、きそ、はってん", "応用、基礎、発展"),
    ("たいほ、きそ、さいばん", "逮捕、起訴、裁判"),
    ("じこ、ちめい、しぼう", "事故、致命、死亡"),
    ("ちず、ちめい、ちり", "地図、地名、地理"),
    ("なんべい、ちり、りょこう", "南米、チリ、旅行"),
    ("よごれ、ちり、そうじ", "汚れ、塵、掃除"),
    ("ちがく、ちり、べんきょう", "地学、地理、勉強"),
    ("ごおん、ほうこう、ばくふ", "御恩、奉公、幕府"),
    ("なんせい、ほうこう、いどう", "南西、方向、移動"),
    ("こうすい、ほうこう、におい", "香水、芳香、匂い"),
    ("けもの、ほうこう、おたけび", "獣、咆哮、雄叫び"),
    ("つみ、りょうしん、かしゃく", "罪、良心、呵責"),
    ("ちち、りょうしん、はは", "父、両親、母"),
    ("せいじ、さんかく、みんしゅう", "政治、参画、民衆"),
    ("すうがく、さんかく、しかく", "数学、三角、四角"),
    ("さんかく、しかく、ろっかく", "三角、四角、六角"),
    ("じゅけん、しかく、べんきょう", "受験、資格、勉強"),
    ("ちょうかく、しかく、きゅうかく", "聴覚、視覚、嗅覚"),
    ("あんさつ、しかく、すぱい", "暗殺、刺客、スパイ"),
    ("どうろ、しかく、ちゅうい", "道路、死角、注意"),
    ("せいじ、かくしん、かくめい", "政治、革新、革命"),
    ("しゅちょう、かくしん、ぎろん", "主張、核心、議論"),
    ("せいこう、かくしん、おうえん", "成功、確信、応援"),
    ("せいじ、せいとう、せんきょ", "政治、政党、選挙"),
    ("せいぎ、せいとう、だとう", "正義、正当、妥当"),
    ("おうけ、せいとう、しょうめい", "王家、正統、証明"),
    ("てすと、せいとう、さいてん", "テスト、正答、採点"),
    ("くーでたー、せんきょ、ていこう", "クーデター、占拠、抵抗"),
    ("かいさん、せんきょ、かいし", "解散、選挙、開始"),
    ("まつり、さいてん、えんにち", "祭り、祭典、縁日"),
    ("てすと、さいてん、まるつけ", "テスト、採点、丸つけ"),
    ("やきゅう、しゅうきゅう、てにす", "野球、蹴球、テニス"),
    ("かいしゃ、しゅうきゅう、ふつか", "会社、週休、二日"),
    ("もじ、かんじ、ぞくじ", "文字、漢字、俗字"),
    ("きぶん、かんじ、きもち", "気分、感じ、気持ち"),
    ("しゅさい、かんじ、のみかい", "主催、幹事、飲み会"),
    ("ぎろん、よち、ざんぞん", "議論、余地、残存"),
    ("よげん、よち、みらい", "予言、予知、未来"),
    ("もしゃ、せいぶつ、すけっち", "模写、静物、スケッチ"),
    ("どうぶつ、せいぶつ、しよくぶつ", "動物、生物、植物"),
    ("かんのうてき、せいてき、えろ", "官能的、性的、エロ"),
    (
        "どうてき、せいてき、すたてぃっく",
        "動的、静的、スタティック",
    ),
    ("せいじか、せいてき、さくりゃく", "政治家、政敵、策略"),
    ("えくせる、ちかん、けつごう", "Excel、置換、結合"),
    ("でんしゃ、ちかん、たいほ", "電車、痴漢、逮捕"),
    (
        "ふぁんたじー、ようせい、どらごん",
        "ファンタジー、妖精、ドラゴン",
    ),
    ("ころな、ようせい、いんせい", "コロナ、陽性、陰性"),
    ("じしゅく、ようせい、むし", "自粛、要請、無視"),
    ("いじん、ようせい、わかさ", "偉人、夭逝、若さ"),
    ("いじめ、むし、ほうち", "いじめ、無視、放置"),
    ("こんちゅう、むし、ようちゅう", "昆虫、虫、幼虫"),
    ("けんぼう、かいせい、ろんぎ", "憲法、改正、論議"),
    ("みょうじ、かいせい、かいめい", "苗字、改姓、改名"),
    ("ほんじつ、かいせい、てんき", "本日、快晴、天気"),
    ("ぶれーき、かいせい、えんじん", "ブレーキ、回生、エンジン"),
    ("なまえ、かいめい、てつづき", "名前、改名、手続き"),
    ("けんきゅう、かいめい、ろんぶん", "研究、解明、論文"),
    ("ごみ、ほうき、きんし", "ゴミ、放棄、禁止"),
    ("べんごし、ほうき、ほうりつ", "弁護士、法規、法律"),
    ("まじょ、ほうき、まほう", "魔女、箒、魔法"),
    ("みんしゅう、ほうき、かくめい", "民衆、蜂起、革命"),
    ("こうじ、しこう、ごねん", "工事、施工、5年"),
    ("しんぽう、しこう、しがつ", "新法、施行、4月"),
    ("てつがく、しこう、ぎろん", "哲学、思考、議論"),
    ("かくりつ、しこう、かいすう", "確率、試行、回数"),
    ("あじわい、しこう、わいん", "味わい、嗜好、ワイン"),
    ("たいほ、こうりゅう、さいばん", "逮捕、勾留、裁判"),
    ("でんげん、こうりゅう、ちょくりゅう", "電源、交流、直流"),
    ("いでんし、ぶんか、きのう", "遺伝子、分化、機能"),
    ("かがく、ぶんか、ぶんげい", "科学、文化、文芸"),
    ("かがく、ゆうき、むき", "化学、有機、無機"),
    ("いし、ゆうき、しんねん", "意思、勇気、信念"),
    ("かわべ、いし、いわ", "川辺、石、岩"),
    ("しんねん、いし、しそう", "信念、意思、思想"),
    ("びょういん、いし、しんさつ", "病院、医師、診察"),
    ("しかい、しんこう、こうえん", "司会、進行、講演"),
    ("せんそう、しんこう、しんりゃく", "戦争、侵攻、侵略"),
    ("しゅうきょう、しんこう、しんねん", "宗教、信仰、信念"),
    ("きんねん、しんこう、しゅうきょう", "近年、新興、宗教"),
    ("びょういん、しかい、はいしゃ", "病院、歯科医、歯医者"),
    ("もや、しかい、あっか", "モヤ、視界、悪化"),
    ("ばんぐみ、しかい、げいにん", "番組、司会、芸人"),
    ("こども、こうえん、おにごっこ", "子供、公園、鬼ごっこ"),
    ("せいじか、こうえん、しちょう", "政治家、講演、視聴"),
    ("ちけっと、こうえん、よやく", "チケット、公演、予約"),
    ("くるま、はいしゃ、すくらっぷ", "車、廃車、スクラップ"),
    ("むしば、はいしゃ、ちりょう", "虫歯、歯医者、治療"),
    ("こんてすと、はいしゃ、ふっかつ", "コンテスト、敗者、復活"),
    ("むりょう、はいしゃ、たくしー", "無料、配車、タクシー"),
    ("じんせい、しょうがい、ろうねん", "人生、生涯、老年"),
    ("ちょうかく、しょうがい、ほじょ", "聴覚、障害、補助"),
    ("ぐんたい、ぶたい、ぜんめつ", "軍隊、部隊、全滅"),
    ("あいどる、ぶたい、おうえん", "アイドル、舞台、応援"),
    ("けいざい、かぶ、げらく", "経済、株、下落"),
    ("やさい、かぶ、りょうり", "野菜、カブ、料理"),
    ("ぺーじ、かぶ、がぞう", "ページ、下部、画像"),
    ("きまつ、かだい、ていしゅつ", "期末、課題、提出"),
    ("のうりょく、かだい、ひょうか", "能力、過大、評価"),
    ("しんらばんしょうをすべるかみ", "森羅万象を統べる神"),
    ("こおりをすべるすけーと", "氷を滑るスケート"),
    ("おわらいをすべるげいにん", "お笑いをスベる芸人"),
    ("ざっしにのるないよう", "雑誌に載る内容"),
    ("くるまにのるひと", "車に乗る人"),
    ("つなみ、てんさい、わざわい", "津波、天災、災い"),
    ("さいのう、てんさい、のうりょく", "才能、天才、能力"),
    ("がぞう、てんさい、きょか", "画像、転載、許可"),
    ("ひょうしき、きんし、かんばん", "標識、禁止、看板"),
    ("こんたくと、きんし、ろうがん", "コンタクト、近視、老眼"),
    ("せいぶつ、きんし、ばくてりあ", "生物、菌糸、バクテリア"),
    ("しょり、こうそく、はんてい", "処理、高速、判定"),
    ("ぶつり、こうそく、げんかい", "物理、光速、限界"),
    ("しんたい、こうそく、たいほ", "身体、拘束、逮捕"),
    ("がっこう、こうそく、るーる", "学校、校則、ルール"),
    ("しへい、こうか、じゅうえん", "紙幣、硬貨、10円"),
    ("ねだん、こうか、かいとり", "値段、高価、買取"),
    ("くすり、こうか、けんしょう", "薬、効果、検証"),
    ("でんちゅう、こうか、かせん", "電柱、高架、架線"),
    ("がっこう、こうか、がっしょう", "学校、校歌、合唱"),
    ("ぱらしゅーと、こうか、らっか", "パラシュート、降下、落下"),
    ("がぞう、かこう、へんしゅう", "画像、加工、編集"),
    ("じょうしょう、かこう、けんしょう", "上昇、下降、減少"),
    ("かせん、かこう、かわべ", "河川、河口、川辺"),
    ("かざん、かこう、ふんか", "火山、火口、噴火"),
    ("いっとうしょう、けんしょう、おうぼ", "一等賞、懸賞、応募"),
    ("かせつ、けんしょう、じっし", "仮説、検証、実施"),
    ("けんぽう、けんしょう、じょうやく", "憲法、憲章、条約"),
    ("じんこう、げんしょう、りゆう", "人口、減少、理由"),
    ("かがく、げんしょう、けんきゅう", "科学、現象、研究"),
    ("ないふ、きょうき、さつがい", "ナイフ、凶器、殺害"),
    ("せいしん、きょうき、はっきょう", "精神、狂気、発狂"),
    ("しゅうきょう、きょうぎ、きょうそ", "宗教、教義、教祖"),
    ("たいおう、きょうぎ、けんとう", "対応、協議、検討"),
    ("すぽーつ、きょうぎ、しょうぶ", "スポーツ、競技、勝負"),
    ("じしょ、きょうぎ、いみ", "辞書、狭義、意味"),
    ("じんじゃ、じしゃ、ぶっきよう", "神社、寺社、仏教"),
    ("へいしゃ、じしゃ、せいひん", "弊社、自社、製品"),
    ("こうぎょう、きかく、とういつ", "工業、規格、統一"),
    ("いべんと、きかく、かいさい", "イベント、企画、開催"),
    ("めがさめたあさ", "目が覚めた朝"),
    ("ねつがさめたりょうり", "熱が冷めた料理"),
    ("どうぶつがないたこえ。", "動物が鳴いた声。"),
    ("かれがないたこえ。", "彼が泣いた声。"),
    ("りょうりがあついのでさます", "料理が熱いので冷ます"),
    ("だいこんがあついのでうすくきる", "大根が厚いので薄く切る"),
    ("へやがあついのですずしくする", "部屋が暑いので涼しくする"),
    ("みらい、こだい、げんだい", "未来、古代、現代"),
    ("せんでん、こだい、こうこく", "宣伝、誇大、広告"),
    ("かじょう、せいさん、しゅうりょう", "過剰、生産、終了"),
    ("さんげき、せいさん、じけん", "惨劇、凄惨、事件"),
    ("けいひ、せいさん、れしーと", "経費、生産、レシート"),
    ("しんぷ、せいしょく、きょうかい", "神父、聖職、教会"),
    ("こうび、せいしょく、しゅっさん", "交尾、生殖、出産"),
    ("やさいをきるほうちょう", "野菜を切る包丁"),
    ("きものをきるしゅみ", "着物を着る趣味"),
    ("さーびす、たいかい、てつづき", "サービス、退会、手続き"),
    ("はなび、たいかい、ゆかた", "花火、大会、浴衣"),
    ("しゅみ、はいかい、はいく", "趣味、俳諧、俳句"),
    ("ろうじん、はいかい、にんちしょう", "老人、徘徊、認知症"),
    ("おやににたかお", "親に似た顔"),
    ("じっくりにたにく", "じっくり煮た肉"),
    ("ちりょう、なんこう、しゅじゅつ", "治療、難航、手術"),
    ("ぬりぐすり、なんこう、ききめ", "塗り薬、軟膏、効き目"),
    ("ようえき、ようかい、ようしつ", "溶液、溶解、溶質"),
    ("おばけ、ようかい、ゆうれい", "お化け、妖怪、幽霊"),
    ("りょうち、りょうかい、りょうど", "領地、領海、領土"),
    ("おーけー、りょうかい、しょうち", "OK、了解、承知"),
    ("がっこう、こうしょう、ばっじ", "学校、校章、バッジ"),
    ("かいぎ、こうしょう、しっぱい", "会議、交渉、失敗"),
    ("ようちえん、ようじ、よういく", "幼稚園、幼児、養育"),
    ("きんきゅう、ようじ、きたく", "緊急、用事、帰宅"),
    ("おやぶん、こぶん", "親分、子分"),
    ("かんぶん、こぶん", "漢文、古文"),
];

// 変換結果が比較的一意なテストケースを無数に持ち、一定の割合を正解することを要求する
// 辞書を更新した結果性能が悪化したら気付ける
#[test]
fn test_accuracy() {
    accuracy_run("test_accuracy", ACCURACY_CASES, false);
}

// 口語表現を中心にテストする
#[test]
fn test_verbal_accuracy() {
    accuracy_run("test_verbal_accuracy", VERBAL_CASES, false);
}

/// MIDベースの文節単位計算でどれだけ同音異義語の判断が向上しているか確認する。
#[test]
fn test_meaning_based_conversion_accuracy() {
    let mut score = 0.0_f64;
    for (input, expect) in MEANING_CASES {
        let mut converter = with_default_dictionary();
        let mut c = ComposingText::default();
        c.insert_str_at_cursor_position(input, &InputStyle::Direct);
        let mut options = request_options(false);
        options.require_japanese_prediction = PredictionMode::Disabled;
        let results = texts(&mut converter, &c, &options);
        let first = results.first().expect("main result 0");
        if first == expect {
            score += 1.0;
        } else if results.len() > 1 && results.get(1).is_some_and(|t| t == expect) {
            score += 0.5;
        } else {
            println!(
                "test_meaning_based_conversion_accuracy Failure: input {input}, expect {expect}, result: {}",
                results
                    .iter()
                    .take(5)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    #[expect(clippy::cast_precision_loss, reason = "件数は小さい")]
    let accuracy = score / MEANING_CASES.len() as f64;
    println!(
        "test_meaning_based_conversion_accuracy Result: accuracy {accuracy}, score {score}, count {}",
        MEANING_CASES.len()
    );
    assert!(accuracy > 0.7); // 0.7 < accuracy
}
