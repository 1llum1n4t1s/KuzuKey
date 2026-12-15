//! ユーザー辞書を LOUDS にする前後の計測（手で流す。結果は ADR-033 に書く）。
//!
//! `cargo test -p kuzukey-server --release --test user_dictionary_bench -- --ignored --nocapture`

use std::path::{Path, PathBuf};
use std::time::Instant;

use kana_kanji_converter::converter_api::convert_request_options::ZenzaiMode;
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::{
    ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode, TypoCorrectionMode,
};
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::{ComposingText, InputStyle};
use kuzukey_server::user_dictionary_cache;

fn dictionary_directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../engine/Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
    )
}

/// 決まった乱数（線形合同法）。
struct Random(u64);

impl Random {
    fn next(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % bound
    }
}

/// 読み 2〜8 文字のひらがなをカタカナにした、(語, 短縮よみ) の合成辞書。5% が短縮よみ。
fn synthetic(count: usize) -> (Vec<DicdataElement>, Vec<DicdataElement>) {
    let kana: Vec<char> = ('ぁ'..='ん').collect();
    let mut random = Random(42);
    let mut words = Vec::new();
    let mut shortcuts = Vec::new();
    for index in 0..count {
        let length = 2 + random.next(7);
        let ruby: String = (0..length)
            .map(|_| {
                let hiragana = kana[random.next(kana.len())];
                char::from_u32(hiragana as u32 + 0x60).unwrap_or(hiragana)
            })
            .collect();
        let element = DicdataElement::with_cid(
            format!("語{index}"),
            ruby,
            CIDData::固有名詞.cid(),
            MIDData::一般.mid(),
            -5.0,
            0.0,
            DicdataElementMetadata::EMPTY,
        );
        if random.next(100) < 5 {
            shortcuts.push(element);
        } else {
            words.push(element);
        }
    }
    (words, shortcuts)
}

fn options(user_dictionary_url: &Path) -> ConvertRequestOptions {
    ConvertRequestOptions::new(
        10,
        PredictionMode::AutoMix,
        PredictionMode::Disabled,
        KeyboardLanguage::JaJP,
        false,
        false,
        false,
        LearningType::Nothing,
        0,
        false,
        PathBuf::from("./test"),
        user_dictionary_url.to_path_buf(),
        TextReplacer::empty(),
        None,
        ZenzaiMode::off(),
        true,
        false,
        TypoCorrectionMode::Automatic,
        None,
    )
}

fn converter() -> KanaKanjiConverter {
    KanaKanjiConverter::with_dictionary_url(&dictionary_directory(), true)
}

/// 1 打鍵（1 文字入力）ごとに候補を求め、その平均 (ms) を返す。
fn per_keystroke_ms(
    converter: &mut KanaKanjiConverter,
    url: &Path,
    sentence: &str,
    repeat: usize,
) -> f64 {
    let options = options(url);
    let mut keystrokes = 0_usize;
    let start = Instant::now();
    for _ in 0..repeat {
        let mut text = ComposingText::default();
        for character in sentence.chars() {
            text.insert_str_at_cursor_position(&character.to_string(), &InputStyle::Direct);
            let _ = converter.request_candidates(&text, &options);
            keystrokes += 1;
        }
    }
    start.elapsed().as_secs_f64() * 1000.0 / keystrokes as f64
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

#[test]
#[ignore = "計測。手で流す"]
fn measure_user_dictionary_loading_and_typing() {
    let char_id = std::fs::read(dictionary_directory().join("louds/charID.chid")).unwrap();
    let no_user = PathBuf::from("./test");
    let fixed = "きょうはいいてんきですね";
    println!("size | step | ms");
    for count in [5_000_usize, 50_000, 100_000] {
        let (words, shortcuts) = synthetic(count);
        let user_sentence = {
            // 辞書の中の読みを 2 つ含む文
            let first = words.iter().find(|e| e.ruby.chars().count() == 4).unwrap();
            let second = words
                .iter()
                .rev()
                .find(|e| e.ruby.chars().count() == 5)
                .unwrap();
            let to_hiragana = |ruby: &str| -> String {
                ruby.chars()
                    .map(|c| char::from_u32(c as u32 - 0x60).unwrap_or(c))
                    .collect()
            };
            format!(
                "きょうは{}と{}です",
                to_hiragana(&first.ruby),
                to_hiragana(&second.ruby)
            )
        };
        println!(
            "{count} | words {} shortcuts {} | sentence with user words: {user_sentence}",
            words.len(),
            shortcuts.len()
        );

        // --- 動的 ---
        let mut dynamic = converter();
        let (w, s) = (words.clone(), shortcuts.clone());
        let start = Instant::now();
        dynamic.import_dynamic_user_dictionary(w, s);
        dynamic.update_user_dictionary_url(&no_user, true);
        println!("{count} | load: dynamic import | {:.1}", ms(start));
        let start = Instant::now();
        let _ = per_keystroke_ms(&mut dynamic, &no_user, "あ", 1);
        println!("{count} | first conversion (dynamic) | {:.1}", ms(start));
        let a = per_keystroke_ms(&mut dynamic, &no_user, fixed, 3);
        let b = per_keystroke_ms(&mut dynamic, &no_user, &user_sentence, 3);
        println!("{count} | keystroke dynamic: fixed sentence | {a:.2}");
        println!("{count} | keystroke dynamic: user-word sentence | {b:.2}");

        // --- LOUDS（キャッシュなし） ---
        let root =
            std::env::temp_dir().join(format!("kuzukey-bench-{}-{count}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut louds = converter();
        let start = Instant::now();
        let (louds_words, other_words) = louds.split_user_dictionary_entries(words.clone());
        let (louds_shortcuts, other_shortcuts) =
            louds.split_user_dictionary_entries(shortcuts.clone());
        let split = ms(start);
        let prepare_start = Instant::now();
        let directory =
            user_dictionary_cache::prepare(&louds, &root, &char_id, &louds_words, &louds_shortcuts)
                .unwrap();
        let prepared = ms(prepare_start);
        let dynamic_left = other_words.len() + other_shortcuts.len();
        louds.import_dynamic_user_dictionary(other_words, other_shortcuts);
        louds.update_user_dictionary_url(&directory, true);
        println!(
            "{count} | load: louds no cache (split {split:.1} + hash/write {prepared:.1}; {dynamic_left} dynamic left) | {:.1}",
            ms(start)
        );

        // --- LOUDS（キャッシュあり） ---
        let start = Instant::now();
        let (louds_words, _) = louds.split_user_dictionary_entries(words.clone());
        let (louds_shortcuts, _) = louds.split_user_dictionary_entries(shortcuts.clone());
        let again =
            user_dictionary_cache::prepare(&louds, &root, &char_id, &louds_words, &louds_shortcuts)
                .unwrap();
        assert_eq!(again, directory);
        println!("{count} | load: louds with cache | {:.1}", ms(start));

        let start = Instant::now();
        let _ = per_keystroke_ms(&mut louds, &directory, "あ", 1);
        println!("{count} | first conversion (louds) | {:.1}", ms(start));
        let a = per_keystroke_ms(&mut louds, &directory, fixed, 3);
        let b = per_keystroke_ms(&mut louds, &directory, &user_sentence, 3);
        println!("{count} | keystroke louds: fixed sentence | {a:.2}");
        println!("{count} | keystroke louds: user-word sentence | {b:.2}");
        let _ = std::fs::remove_dir_all(&root);
    }

    // ユーザー辞書の LOUDS が無いとき（比較の基準）
    let mut none = converter();
    none.update_user_dictionary_url(&no_user, true);
    let _ = per_keystroke_ms(&mut none, &no_user, "あ", 1);
    println!(
        "0 | keystroke no user dictionary: fixed sentence | {:.2}",
        per_keystroke_ms(&mut none, &no_user, fixed, 3)
    );

    // 既定辞書の存在しない louds/user{N}.loudstxt3 を開こうとする失敗の時間
    let missing = dictionary_directory().join("louds/user0.loudstxt3");
    assert!(!missing.exists());
    let start = Instant::now();
    for _ in 0..10_000 {
        let _ = std::fs::read(&missing);
    }
    println!(
        "0 | one failed open of louds/user0.loudstxt3 (us) | {:.1}",
        ms(start) * 1000.0 / 10_000.0
    );
}
