use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use kana_kanji_converter::conversion_algorithms::Kana2Kanji;
use kana_kanji_converter::conversion_algorithms::zenzai::{
    Sentence, SentenceModel, SentenceModelRef, SentenceRequest, SentenceWord, UserWord,
    ZenzaiCache, conversion_count,
};
use kana_kanji_converter::converter_api::convert_request_options::{
    ZenzaiMode, ZenzaiV3DependentMode, ZenzaiVersionDependentMode,
};
use kana_kanji_converter::converter_api::{Candidate, ConvertRequestOptions, KanaKanjiConverter};
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::dicdata_store_state::DicdataStoreState;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use kana_kanji_converter::input_management::{ComposingText, InputStyle};

fn dictionary() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
    )
}

fn converter() -> (Kana2Kanji, DicdataStoreState) {
    let dicdata_store = DicdataStore::new(&dictionary(), true);
    let state = dicdata_store.prepare_state();
    (Kana2Kanji::new(dicdata_store), state)
}

type Asked = (String, String, Vec<UserWord>, bool);

#[derive(Debug, Default)]
struct Fixed {
    sentences: Vec<Sentence>,
    asked: Mutex<Vec<Asked>>,
}

impl SentenceModel for Fixed {
    fn convert(&self, request: &SentenceRequest<'_>) -> Vec<Sentence> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((
                request.left_context.to_string(),
                request.reading.to_string(),
                request.user_words.to_vec(),
                request.thorough,
            ));
        self.sentences.clone()
    }
}

impl Fixed {
    fn last(&self) -> Asked {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .last()
            .cloned()
            .unwrap_or_default()
    }
}

fn sentence(words: &[(&str, &str)]) -> Sentence {
    words
        .iter()
        .map(|(reading, word)| SentenceWord {
            reading: (*reading).to_string(),
            word: (*word).to_string(),
        })
        .collect()
}

fn model(sentences: &[&[(&str, &str)]]) -> Arc<Fixed> {
    Arc::new(Fixed {
        sentences: sentences.iter().map(|words| sentence(words)).collect(),
        asked: Mutex::default(),
    })
}

fn typed(keys: &str) -> ComposingText {
    let mut text = ComposingText::default();
    for key in keys.chars() {
        text.insert_str_at_cursor_position(&key.to_string(), &InputStyle::Roman2Kana);
    }
    text
}

fn mode(inference_limit: isize, defer_pending_input: bool) -> ZenzaiMode {
    let mut mode = ZenzaiMode::on(
        PathBuf::new(),
        inference_limit,
        true,
        None,
        ZenzaiVersionDependentMode::V3(ZenzaiV3DependentMode {
            left_side_context: Some("左の文。".to_string()),
            ..Default::default()
        }),
    );
    mode.defer_pending_input = defer_pending_input;
    mode
}

fn convert(
    (kana_kanji, state): &mut (Kana2Kanji, DicdataStoreState),
    input: &ComposingText,
    model: &Arc<Fixed>,
    mode: &ZenzaiMode,
    cache: Option<&ZenzaiCache>,
) -> Option<(Vec<Candidate>, ZenzaiCache)> {
    let model = SentenceModelRef(Arc::clone(model) as Arc<dyn SentenceModel>);
    let (eos, _, cache) = kana_kanji.all_sentence_model(input, &model, cache, mode, state)?;
    let candidates = eos
        .lock()
        .get_candidate_data()
        .iter()
        .map(|data| kana_kanji.process_clause_candidate(data))
        .collect();
    Some((candidates, cache))
}

fn texts(candidates: &[Candidate]) -> Vec<&str> {
    candidates.iter().map(|c| c.text.as_str()).collect()
}

fn covers(candidate: &Candidate, ruby: &str) -> bool {
    let words: String = candidate.data.iter().map(|e| e.word.as_str()).collect();
    let rubies: String = candidate.data.iter().map(|e| e.ruby.as_str()).collect();
    words == candidate.text && rubies == ruby
}

#[test]
fn test_sentences_become_words_in_the_order_of_the_model() {
    let mut converter = converter();
    let model = model(&[
        &[("きょうは", "凶は"), ("あめ", "飴")],
        &[("きょう", "今日"), ("は", "は"), ("あめ", "雨")],
    ]);
    let result = convert(
        &mut converter,
        &typed("kyouhaame"),
        &model,
        &mode(1, false),
        None,
    );
    let (candidates, _) = result.unwrap_or_default_for_test();
    assert_eq!(texts(&candidates), ["凶は飴", "今日は雨"]);
    for candidate in &candidates {
        assert!(covers(candidate, "キョウハアメ"), "{candidate:?}");
    }
    let (left, reading, _, thorough) = model.last();
    assert_eq!(
        (left.as_str(), reading.as_str()),
        ("左の文。", "きょうはあめ")
    );
    assert!(!thorough);
}

#[test]
fn test_a_word_missing_from_the_dictionary_is_added() {
    let mut converter = converter();
    let model = model(&[&[("きょう", "卿〓"), ("は", "は")]]);
    let result = convert(
        &mut converter,
        &typed("kyouha"),
        &model,
        &mode(1, false),
        None,
    );
    let (candidates, _) = result.unwrap_or_default_for_test();
    assert_eq!(texts(&candidates), ["卿〓は"]);
    assert!(candidates.iter().all(|c| covers(c, "キョウハ")));
}

#[test]
fn test_a_sentence_with_another_reading_is_ignored() {
    let mut converter = converter();
    let wrong = model(&[&[("きのう", "昨日"), ("は", "は")]]);
    let none = model(&[]);
    for model in [wrong, none] {
        let result = convert(
            &mut converter,
            &typed("kyouha"),
            &model,
            &mode(1, false),
            None,
        );
        assert!(result.is_none());
    }
}

#[test]
fn test_a_pending_letter_reuses_the_previous_result() {
    let mut converter = converter();
    let model = model(&[&[("きょう", "凶")]]);
    let result = convert(&mut converter, &typed("kyou"), &model, &mode(1, true), None);
    let (_, cache) = result.unwrap_or_default_for_test();
    let before = conversion_count();
    let result = convert(
        &mut converter,
        &typed("kyouh"),
        &model,
        &mode(1, true),
        Some(&cache),
    );
    let (candidates, _) = result.unwrap_or_default_for_test();
    assert_eq!(conversion_count(), before);
    assert_eq!(texts(&candidates), ["凶h"]);
}

#[test]
fn test_registered_words_reach_the_model() {
    let mut converter = converter();
    converter.1.import_dynamic_user_dictionary(
        vec![DicdataElement::with_cid(
            "葛餅鍵",
            "クズモチ",
            1288,
            501,
            -5.0,
            0.0,
            DicdataElementMetadata::IS_FROM_USER_DICTIONARY,
        )],
        Vec::new(),
    );
    let model = model(&[&[("くずもち", "葛餅鍵"), ("は", "は")]]);
    let result = convert(
        &mut converter,
        &typed("kuzumotiha"),
        &model,
        &mode(4, false),
        None,
    );
    let (candidates, _) = result.unwrap_or_default_for_test();
    assert_eq!(texts(&candidates), ["葛餅鍵は"]);
    let (_, _, words, thorough) = model.last();
    assert!(thorough);
    assert!(
        words
            .iter()
            .any(|w| w.reading == "くずもち" && w.word == "葛餅鍵" && w.registered),
        "{words:?}"
    );
}

#[test]
fn test_a_failure_after_a_success_converts_with_the_dictionary() {
    let model = model(&[&[("きょう", "今日"), ("は", "は"), ("あめ", "雨")]]);
    let mut with_model = mode(1, false);
    with_model.sentence_model = Some(SentenceModelRef(
        Arc::clone(&model) as Arc<dyn SentenceModel>
    ));
    let convert = |converter: &mut KanaKanjiConverter, keys: &str| {
        let options = ConvertRequestOptions {
            zenzai_mode: with_model.clone(),
            ..ConvertRequestOptions::default_options()
        };
        let results = converter.request_candidates(&typed(keys), &options);
        results
            .main_results
            .iter()
            .map(|candidate| candidate.text.clone())
            .collect::<Vec<_>>()
    };
    let mut converter = KanaKanjiConverter::with_dictionary_url(&dictionary(), false);
    let first = convert(&mut converter, "kyouhaame");
    assert_eq!(first.first().map(String::as_str), Some("今日は雨"));
    for keys in ["kyouhaamega", "kyouhaamegafuru", "kyouhaamega"] {
        let mut fresh = KanaKanjiConverter::with_dictionary_url(&dictionary(), false);
        assert_eq!(
            convert(&mut converter, keys),
            convert(&mut fresh, keys),
            "{keys}"
        );
    }
}

#[test]
fn test_turning_the_model_off_converts_with_the_dictionary() {
    let model = model(&[&[("きょう", "今日"), ("は", "は"), ("あめ", "雨")]]);
    let mut on = mode(1, false);
    on.sentence_model = Some(SentenceModelRef(model as Arc<dyn SentenceModel>));
    let convert = |converter: &mut KanaKanjiConverter, keys: &str, zenzai_mode: &ZenzaiMode| {
        let options = ConvertRequestOptions {
            zenzai_mode: zenzai_mode.clone(),
            ..ConvertRequestOptions::default_options()
        };
        converter
            .request_candidates(&typed(keys), &options)
            .main_results
            .iter()
            .map(|candidate| candidate.text.clone())
            .collect::<Vec<_>>()
    };
    let off = ZenzaiMode::off();
    for keys in ["kyouhaame", "kyouhaamega", "kyouha"] {
        let mut converter = KanaKanjiConverter::with_dictionary_url(&dictionary(), false);
        convert(&mut converter, "kyouhaame", &on);
        let mut fresh = KanaKanjiConverter::with_dictionary_url(&dictionary(), false);
        assert_eq!(
            convert(&mut converter, keys, &off),
            convert(&mut fresh, keys, &off),
            "{keys}"
        );
    }
}

#[test]
fn test_a_sentence_split_inside_a_grapheme_is_ignored() {
    let mut converter = converter();
    let mut input = ComposingText::default();
    input.insert_str_at_cursor_position("❤\u{fe0f}すき", &InputStyle::Direct);
    let split = model(&[&[("❤", "❤"), ("\u{fe0f}", "\u{fe0f}"), ("すき", "好き")]]);
    assert!(convert(&mut converter, &input, &split, &mode(1, false), None).is_none());
    let whole = model(&[&[("❤\u{fe0f}", "❤\u{fe0f}"), ("すき", "好き")]]);
    let result = convert(&mut converter, &input, &whole, &mode(1, false), None);
    let (candidates, _) = result.unwrap_or_default_for_test();
    assert_eq!(texts(&candidates), ["❤\u{fe0f}好き"]);
}

trait OrEmpty {
    fn unwrap_or_default_for_test(self) -> (Vec<Candidate>, ZenzaiCache);
}

impl OrEmpty for Option<(Vec<Candidate>, ZenzaiCache)> {
    fn unwrap_or_default_for_test(self) -> (Vec<Candidate>, ZenzaiCache) {
        assert!(self.is_some(), "変換の結果が無い");
        self.unwrap_or_else(|| {
            let cache = ZenzaiCache::new_with_lattice(
                ComposingText::default(),
                kana_kanji_converter::conversion_algorithms::zenzai::PrefixConstraint::from_bytes(
                    Vec::new(),
                ),
                None,
                None,
                None,
                None,
            );
            (Vec::new(), cache)
        })
    }
}
