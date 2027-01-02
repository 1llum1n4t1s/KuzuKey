use std::path::PathBuf;

use kana_kanji_converter::converter_api::{
    Candidate, ConversionSessionID, ConvertRequestOptions, KanaKanjiConverter,
};
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::input_management::{ComposingText, InputStyle};

fn converter() -> KanaKanjiConverter {
    let dictionary = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
    );
    KanaKanjiConverter::new(DicdataStore::new(&dictionary, true))
}

fn options(n_best: usize) -> ConvertRequestOptions {
    ConvertRequestOptions {
        n_best,
        ..ConvertRequestOptions::default_options()
    }
}

fn typed(text: &str, style: &InputStyle) -> ComposingText {
    let mut composing = ComposingText::default();
    for character in text.chars() {
        composing.insert_str_at_cursor_position(&character.to_string(), style);
    }
    composing
}

fn convert(
    converter: &mut KanaKanjiConverter,
    session: &ConversionSessionID,
    input: &ComposingText,
    options: &ConvertRequestOptions,
) -> Vec<Candidate> {
    converter
        .with_session(session, |converter| {
            converter.request_candidates(input, options).main_results
        })
        .unwrap_or_default()
}

fn shown(candidates: &[Candidate]) -> Vec<(String, String)> {
    candidates
        .iter()
        .map(|candidate| (candidate.text.clone(), format!("{:?}", candidate.value)))
        .collect()
}

fn assert_same(
    asked: (&ComposingText, &ConvertRequestOptions),
    searched: [(&ComposingText, &ConvertRequestOptions); 2],
) {
    let mut alone = converter();
    let session = alone.create_session();
    let expected = shown(&convert(&mut alone, &session, asked.0, asked.1));
    assert!(!expected.is_empty());

    let mut together = converter();
    let first = together.create_session();
    let second = together.create_session();
    together.search_together(
        (&first, searched[0].0, searched[0].1),
        (&second, searched[1].0, searched[1].1),
    );
    for session in [&first, &second] {
        let found = shown(&convert(&mut together, session, asked.0, asked.1));
        assert_eq!(found, expected);
    }
}

#[test]
fn searching_together_keeps_every_candidate() {
    let whole = typed("きょうはあついおちゃをのみました", &InputStyle::Direct);
    let roman = typed("kyouhaatsuiochawonomimasita", &InputStyle::Roman2Kana);
    let (few, many) = (options(10), options(20));
    assert_same((&whole, &few), [(&whole, &few), (&whole, &few)]);
    assert_same((&whole, &many), [(&whole, &many), (&whole, &many)]);
    assert_same((&roman, &few), [(&roman, &few), (&roman, &few)]);
}

#[test]
fn a_search_for_another_request_is_not_used() {
    let whole = typed("あついおちゃ", &InputStyle::Direct);
    let other = typed("さむいあさ", &InputStyle::Direct);
    let (few, many) = (options(3), options(20));
    assert_same((&whole, &many), [(&other, &many), (&whole, &few)]);
}
