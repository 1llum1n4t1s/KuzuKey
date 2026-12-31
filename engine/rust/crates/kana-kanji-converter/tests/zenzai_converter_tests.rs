//! `Tests/KanaKanjiConverterModuleWithDefaultDictionaryTests/ConverterTests/ZenzaiTests.swift` のうち、モデルが要らないもの
//!
//! 元のファイルは全体が `#if Zenzai || ZenzaiCPU` の中にある。次のテストは zenz のモデル（`zenz.gguf` など）、
//! 外部の n-gram ファイル、環境変数が要るので移していない（モデルは取得しない方針）:
//! - `testFullConversion`, `testGradualConversion_Roman2KanaDoesNotPromoteUnevaluatedDraft`,
//!   `testGradualConversionDoesNotReusePrefixEvaluatedForPrediction`, `testGradualConversion`,
//!   `testGradualConversion_Roman2Kana`, `testGradualConversion_AZIK`, `testDesktopPredictiveInput_Roman2Kana`,
//!   `testPrefixCandidateConstrainsFollowingConversion`, `testPrefixCandidateFiltersCandidatesMixedAfterZenzaiConversion`,
//!   `testPrefixCandidateUsesUnparsedTemplateTextForPredictions`, `testIOSDirectIncrementalInput`,
//!   `testRepeatedCompositionMemoization`, `testTypoCorrection_OneShot_Roman2Kana`, `testGradualTypoCorrection_NGram`
//! - `ZenzaiTypoFingerprintTests.testGradualNGramCandidateFingerprint`（n-gram のファイルと環境変数が要る）

use std::path::{Path, PathBuf};

use kana_kanji_converter::conversion_algorithms::Kana2Kanji;
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::input_management::{ComposingText, InputStyle, InputTableID};
use swift_utils::array_utils::has_prefix;
use swift_utils::characters;

fn dictionary_url() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
    )
}

/// 入力が最初に「変換対象の先頭が書き換わる」ところの（書き換え前, 書き換え後）
fn first_tail_rewrite(
    sequence: &str,
    input_style: &InputStyle,
) -> Option<(ComposingText, ComposingText)> {
    let mut current = ComposingText::default();
    for character in characters(sequence) {
        let old = current.clone();
        current.insert_str_at_cursor_position(character.as_str(), input_style);
        if !old.convert_target().is_empty()
            && !has_prefix(
                &characters(current.convert_target()),
                &characters(old.convert_target()),
            )
        {
            return Some((old, current));
        }
    }
    None
}

fn assert_incremental_matches_full(
    kana_kanji: &mut Kana2Kanji,
    state: &mut kana_kanji_converter::dictionary_management::dicdata_store_state::DicdataStoreState,
    old: &ComposingText,
    new: &ComposingText,
) {
    let (_, old_lattice) = kana_kanji.kana2lattice_all(old, 2, false, None, state);
    let incremental_lattice = kana_kanji.build_lattice_with_incremental_cache(
        new,
        new.input().len(),
        characters(new.convert_target()).len(),
        Some((old, &old_lattice)),
        state,
    );
    let (incremental_result, _) =
        kana_kanji.kana2lattice_all(new, 2, false, Some(incremental_lattice), state);
    let (full_result, _) = kana_kanji.kana2lattice_all(new, 2, false, None, state);
    let incremental_candidates: Vec<_> = incremental_result
        .lock()
        .get_candidate_data()
        .iter()
        .map(|data| kana_kanji.process_clause_candidate(data))
        .collect();
    let full_candidates: Vec<_> = full_result
        .lock()
        .get_candidate_data()
        .iter()
        .map(|data| kana_kanji.process_clause_candidate(data))
        .collect();
    assert_eq!(
        incremental_candidates
            .iter()
            .map(|candidate| candidate.text.clone())
            .collect::<Vec<_>>(),
        full_candidates
            .iter()
            .map(|candidate| candidate.text.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        incremental_candidates
            .iter()
            .map(|candidate| candidate.value)
            .collect::<Vec<_>>(),
        full_candidates
            .iter()
            .map(|candidate| candidate.value)
            .collect::<Vec<_>>()
    );
}

#[test]
fn test_incremental_lattice_matches_full_rebuild_for_roman_and_azik_tail_rewrites() {
    let dictionary: &Path = &dictionary_url();
    let dicdata_store = DicdataStore::new(dictionary, true);
    let mut state = dicdata_store.prepare_state();
    let mut kana_kanji = Kana2Kanji::new(dicdata_store);

    let roman = first_tail_rewrite("konobunshou", &InputStyle::Roman2Kana);
    let azik = first_tail_rewrite("konobjxp", &InputStyle::Mapped(InputTableID::DefaultAZIK));
    assert!(roman.is_some());
    assert!(azik.is_some());
    if let Some((old, new)) = &roman {
        assert_incremental_matches_full(&mut kana_kanji, &mut state, old, new);
    }
    if let Some((old, new)) = &azik {
        assert_incremental_matches_full(&mut kana_kanji, &mut state, old, new);
    }
}

/// 20 打鍵を超えても、かなで 20 字以内の語は、1 打鍵ずつ打っても一括と同じく引ける（ADR-066）
#[test]
fn test_long_roman_words_survive_typing_one_key_at_a_time() {
    let dictionary: &Path = &dictionary_url();
    let mut kana_kanji = Kana2Kanji::new(DicdataStore::new(dictionary, true));
    let mut state = kana_kanji.dicdata_store.prepare_state();
    let word = DicdataElement::new(
        "ＡＡＡ",
        "ヨロシクオネガイイタシマス",
        CIDData::固有名詞.cid(),
        CIDData::固有名詞.cid(),
        MIDData::一般.mid(),
        -5.0,
        0.0,
        DicdataElementMetadata::EMPTY,
    );
    state.import_dynamic_user_dictionary(vec![word], Vec::new());
    for sequence in [
        "yorosikuonegaiitasimasu",
        "watashihayorosikuonegaiitasimasutokakimasita",
    ] {
        let style = InputStyle::Roman2Kana;
        let mut keys = characters(sequence).into_iter();
        let mut current = ComposingText::default();
        current.insert_str_at_cursor_position(keys.next().unwrap().as_str(), &style);
        let mut step = kana_kanji.kana2lattice_all(&current, 10, false, None, &mut state);
        for key in keys {
            let previous = current.clone();
            current.insert_str_at_cursor_position(key.as_str(), &style);
            let difference = current.difference_suffix(&previous);
            step = kana_kanji.kana2lattice_changed(
                &current,
                10,
                difference,
                (&previous, &step.1),
                false,
                &mut state,
            );
        }
        let (full, _) = kana_kanji.kana2lattice_all(&current, 10, false, None, &mut state);
        let [typed, full] = [&step.0, &full].map(|result| {
            let data = result.lock().get_candidate_data();
            data.iter()
                .map(|data| kana_kanji.process_clause_candidate(data).text)
                .collect::<Vec<_>>()
        });
        assert!(full.iter().any(|text| text.contains("ＡＡＡ")), "{full:?}");
        assert_eq!(typed, full);
    }
}
