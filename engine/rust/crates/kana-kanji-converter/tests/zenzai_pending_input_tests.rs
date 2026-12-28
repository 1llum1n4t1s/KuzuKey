//! ローマ字の打ちかけが残る打鍵は、モデルを呼ばず、前の打鍵の結果を引き継ぐ（ADR-051。本家と違う挙動）。
//! モデルが要らない範囲（`Kana2Kanji::all_zenzai_for_pending_input`）を、辞書だけで確かめる。

use std::path::{Path, PathBuf};

use kana_kanji_converter::conversion_algorithms::Kana2Kanji;
use kana_kanji_converter::conversion_algorithms::lattice_node::LatticeNodeRef;
use kana_kanji_converter::conversion_algorithms::zenzai::{PrefixConstraint, ZenzaiCache};
use kana_kanji_converter::converter_api::Candidate;
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::dicdata_store_state::DicdataStoreState;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use kana_kanji_converter::input_management::{ComposingCount, ComposingText, InputStyle};

fn dictionary_url() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary/azooKey_dictionary_storage/Dictionary",
    )
}

fn converter() -> (Kana2Kanji, DicdataStoreState) {
    let dictionary: &Path = &dictionary_url();
    let dicdata_store = DicdataStore::new(dictionary, true);
    let state = dicdata_store.prepare_state();
    (Kana2Kanji::new(dicdata_store), state)
}

/// ローマ字を 1 字ずつ打った入力
fn typed(keys: &str) -> ComposingText {
    let mut text = ComposingText::default();
    for key in keys.chars() {
        text.insert_str_at_cursor_position(&key.to_string(), &InputStyle::Roman2Kana);
    }
    text
}

fn candidates_of(kana_kanji: &Kana2Kanji, result: &LatticeNodeRef) -> Vec<Candidate> {
    result
        .lock()
        .get_candidate_data()
        .iter()
        .map(|data| kana_kanji.process_clause_candidate(data))
        .collect()
}

/// `keys` の入力で辞書の最良の候補を先頭として確定した、前の打鍵のキャッシュ
fn settled_cache(
    kana_kanji: &mut Kana2Kanji,
    state: &mut DicdataStoreState,
    keys: &str,
) -> (ZenzaiCache, Candidate) {
    let input = typed(keys);
    let (result, lattice) = kana_kanji.kana2lattice_all(&input, 1, false, None, state);
    let best = candidates_of(kana_kanji, &result)
        .into_iter()
        .next()
        .unwrap_or_else(|| Candidate::simple("", 0.0, ComposingCount::InputCount(0), 0, vec![]));
    assert!(!best.text.is_empty(), "{keys}");
    let cache = ZenzaiCache::new_with_lattice(
        input,
        PrefixConstraint::from_bytes(best.text.clone().into_bytes()),
        Some(best.clone()),
        Some(best.clone()),
        None,
        Some(lattice),
    );
    (cache, best)
}

#[test]
fn test_pending_input_shows_the_previous_top_and_keeps_the_cache() {
    let (mut kana_kanji, mut state) = converter();
    let (cache, shown) = settled_cache(&mut kana_kanji, &mut state, "kyou");
    for keys in ["kyouh", "kyouhy"] {
        let input = typed(keys);
        let deferred = kana_kanji.all_zenzai_for_pending_input(&input, &cache, &mut state);
        assert!(deferred.is_some(), "{keys}");
        let Some((eos, _, next)) = deferred else {
            return;
        };
        // 結果は 1 件で、前の先頭の候補に打ちかけが続く
        let candidates = candidates_of(&kana_kanji, &eos);
        assert_eq!(candidates.len(), 1, "{keys}");
        let text = candidates
            .first()
            .map(|c| c.text.as_str())
            .unwrap_or_default();
        assert!(text.starts_with(&shown.text), "{keys}: {text}");
        assert!(
            text.ends_with(keys.trim_start_matches("kyou")),
            "{keys}: {text}"
        );
        // キャッシュは前の打鍵のまま（次の打鍵は、打ちかけがなかった場合と同じになる）
        assert_eq!(next.input_data, cache.input_data);
        assert_eq!(next.prefix_constraint, cache.prefix_constraint);
        assert_eq!(
            next.satisfying_candidate.map(|c| c.text),
            cache.satisfying_candidate.clone().map(|c| c.text)
        );
        assert_eq!(
            next.evaluated_satisfying_candidate.map(|c| c.text),
            cache.evaluated_satisfying_candidate.clone().map(|c| c.text)
        );
    }
}

#[test]
fn test_pending_input_falls_back_when_the_cache_does_not_continue() {
    let (mut kana_kanji, mut state) = converter();
    let (cache, _) = settled_cache(&mut kana_kanji, &mut state, "kyou");
    for (keys, reason) in [
        // 打ちかけが残っていない
        ("kyouha", "かなが確定した"),
        ("kyou", "同じ入力"),
        // 打ちかけを除いた読みが、前の打鍵の読みと違う
        ("kyouhak", "前のキャッシュより 1 字以上先"),
        ("kyounk", "n と子音で「ん」が確定した"),
        ("kyouhh", "子音の重ねで「っ」が確定した"),
        ("kyo", "前のキャッシュより短い（削除の後）"),
    ] {
        let input = typed(keys);
        assert!(
            kana_kanji
                .all_zenzai_for_pending_input(&input, &cache, &mut state)
                .is_none(),
            "{keys}: {reason} ({:?})",
            input.convert_target()
        );
    }

    // 打ちかけを除いた読みが、キャッシュを作った入力の読みと同じときだけ引き継ぐ
    let cache = ZenzaiCache::new(
        ComposingText::new(0, Vec::new(), "きょうは".to_string()),
        PrefixConstraint::from_bytes(Vec::new()),
        None,
        None,
        None,
    );
    let continues = |target: &str, dropped: usize| {
        let next = ComposingText::new(0, Vec::new(), target.to_string());
        cache.continues_with_pending_input(&next, dropped)
    };
    assert!(continues("きょうはk", 1));
    assert!(continues("きょうはky", 2));
    // 打ちかけが無ければ、読み全体を比べる
    assert!(continues("きょうは", 0));
    // 「ん」「っ」が確定した、1 字以上先へ進んだ、削除で戻った
    assert!(!continues("きょうはんk", 1));
    assert!(!continues("きょうはっk", 1));
    assert!(!continues("きょうはかk", 1));
    assert!(!continues("きょうk", 1));
    assert!(!continues("あ", 5));
}

#[test]
fn test_pending_input_falls_back_when_no_draft_satisfies_the_constraint() {
    let (mut kana_kanji, mut state) = converter();
    let (mut cache, _) = settled_cache(&mut kana_kanji, &mut state, "kyou");
    // 辞書の語のどれとも合わない表記を、前の先頭の候補にする
    let word = DicdataElement::with_cid(
        "ほげほげ",
        "キョウ",
        0,
        0,
        0.0,
        0.0,
        DicdataElementMetadata::EMPTY,
    );
    cache.satisfying_candidate = Some(Candidate::simple(
        "ほげほげ",
        0.0,
        ComposingCount::InputCount(0),
        0,
        vec![word],
    ));
    let input = typed("kyouh");
    assert!(
        kana_kanji
            .all_zenzai_for_pending_input(&input, &cache, &mut state)
            .is_none()
    );
}
