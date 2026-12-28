//! `Tests/KanaKanjiConverterModuleTests/ConverterAPI/EnglishDictionaryTests.swift` の移植（11 件）。期待値は元のまま。
#![expect(
    clippy::expect_used,
    reason = "テストの補助関数。同梱データの読み込みで、失敗したらテストが失敗してよい"
)]

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kana_kanji_converter::converter_api::convert_request_options::{
    TypoCorrectionMode, ZenzaiMode,
};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::{
    Candidate, ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode,
};
use kana_kanji_converter::dictionary_management::data_structure::{DictionaryBuilder, Louds};
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::entry::{
    CIDData, DicdataElement, DicdataElementMetadata, MIDData,
};
use kana_kanji_converter::dictionary_management::learning_memory::{
    LearningConfig, TemporalLearningMemoryTrie,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::{ComposingCount, ComposingText, InputStyle};
use swift_utils::{Character, characters};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn count_of(s: &str) -> isize {
    isize::try_from(characters(s).len()).unwrap_or(isize::MAX)
}

fn entry(word: &str, ruby: &str, mid: i64, value: f32) -> DicdataElement {
    DicdataElement::with_cid(
        word,
        ruby,
        CIDData::固有名詞.cid(),
        mid,
        value,
        0.0,
        DicdataElementMetadata::EMPTY,
    )
}

fn plain_entry(word: &str, value: f32) -> DicdataElement {
    entry(word, word, MIDData::一般.mid(), value)
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create dir");
    for item in fs::read_dir(from).expect("read dir") {
        let item = item.expect("dir entry");
        let target = to.join(item.file_name());
        if item.file_type().expect("file type").is_dir() {
            copy_dir(&item.path(), &target);
        } else {
            fs::copy(item.path(), &target).expect("copy");
        }
    }
}

struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn char_map(url: &Path) -> HashMap<Character, u8> {
    let chars = fs::read_to_string(url.join("louds/charID.chid")).expect("read charID");
    characters(&chars)
        .into_iter()
        .enumerate()
        .map(|(offset, c)| (c, u8::try_from(offset).expect("charID offset")))
        .collect()
}

fn with_dictionary(body: impl FnOnce(&Path)) {
    let url = std::env::temp_dir().join(format!(
        "EnglishDictionary-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&url);
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Tests/KanaKanjiConverterModuleTests/DictionaryMock");
    copy_dir(&source, &url);
    let _cleanup = Cleanup(url.clone());
    let louds = url.join("louds");
    let map = char_map(&url);
    let entries = vec![
        entry("Yahoo!", "Yahoo!", MIDData::一般.mid(), -8.0),
        entry("yahoo!", "yahoo!", MIDData::一般.mid(), -8.0),
        entry("Who?", "Who?", MIDData::一般.mid(), -8.0),
        entry("Hello, World", "Hello, World", MIDData::一般.mid(), -8.0),
        entry("Key:Value", "Key:Value", MIDData::一般.mid(), -8.0),
        entry("Steins;Gate", "Steins;Gate", MIDData::一般.mid(), -8.0),
        entry("key=value", "key=value", MIDData::一般.mid(), -8.0),
        entry("Ready! Go", "Ready! Go", MIDData::一般.mid(), -8.0),
        entry("Key=", "Key=", MIDData::一般.mid(), -8.0),
        entry("invalid!!_", "invalid!!_", MIDData::一般.mid(), -8.0),
        entry("New York", "New York", MIDData::一般.mid(), -8.0),
        entry("new york", "new york", MIDData::一般.mid(), -8.0),
        entry("U.S. Army", "U.S. Army", MIDData::一般.mid(), -8.0),
        entry("dogs' food", "dogs' food", MIDData::一般.mid(), -8.0),
        entry("AT&T Inc.", "AT&T Inc.", MIDData::一般.mid(), -8.0),
        entry("3M Company", "3M Company", MIDData::一般.mid(), -8.0),
        entry("New  Invalid_", "New  Invalid_", MIDData::一般.mid(), -8.0),
        entry("New Invalid_", "New Invalid_", MIDData::一般.mid(), -8.0),
        entry("don't", "don't", MIDData::一般.mid(), -8.0),
        entry("Don't", "Don't", MIDData::一般.mid(), -8.0),
        entry("don’t", "don’t", MIDData::一般.mid(), -8.0),
        entry("I'm", "I'm", MIDData::一般.mid(), -8.0),
        entry("O'Reilly", "O'Reilly", MIDData::一般.mid(), -8.0),
        entry("dogs'", "dogs'", MIDData::一般.mid(), -8.0),
        entry("dogs’", "dogs’", MIDData::一般.mid(), -8.0),
        entry("AT&T", "AT&T", MIDData::一般.mid(), -8.0),
        entry("R&D", "R&D", MIDData::一般.mid(), -8.0),
        entry("U.S.", "U.S.", MIDData::一般.mid(), -8.0),
        entry("Node.js", "Node.js", MIDData::一般.mid(), -8.0),
        entry("v1.2", "v1.2", MIDData::一般.mid(), -8.0),
        entry("word&_", "word&_", MIDData::一般.mid(), -8.0),
        entry("word..x_", "word..x_", MIDData::一般.mid(), -8.0),
        entry("GPT-4", "GPT-4", MIDData::一般.mid(), -7.0),
        entry("gpt-4", "gpt-4", MIDData::一般.mid(), -9.0),
        entry("GPT-5", "GPT-5", MIDData::一般.mid(), -10.0),
        entry("GPT4", "GPT4", MIDData::一般.mid(), -11.0),
        entry("3M", "3M", MIDData::一般.mid(), -8.0),
        entry("Wi-Fi", "Wi-Fi", MIDData::一般.mid(), -10.0),
        entry("123", "123", MIDData::一般.mid(), -1.0),
        entry("GitHub", "GitHub", MIDData::一般.mid(), -8.0),
        entry("GitLab", "GitLab", MIDData::一般.mid(), -10.0),
        entry("github", "github", MIDData::一般.mid(), -9.0),
        entry(
            "QzEnglishFixture",
            "QzEnglishFixture",
            MIDData::一般.mid(),
            -1.0,
        ),
        entry("GitHub", "GitHub", MIDData::組織.mid(), -12.0),
        entry("ギット", "Git", MIDData::一般.mid(), -1.0),
    ];
    DictionaryBuilder::export_dictionary(&entries, &louds, "", true, &map, None).expect("export");
    body(&url);
}

fn texts(candidates: &[Candidate]) -> Vec<String> {
    candidates.iter().map(|c| c.text.clone()).collect()
}

fn strs(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn set(items: &[&str]) -> HashSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn options(url: &Path, english: PredictionMode, roman: bool) -> ConvertRequestOptions {
    ConvertRequestOptions::new(
        10,
        PredictionMode::Disabled,
        english,
        KeyboardLanguage::EnUS,
        roman,
        false,
        false,
        LearningType::Nothing,
        65536,
        false,
        url.to_path_buf(),
        url.to_path_buf(),
        TextReplacer::empty(),
        Some(Vec::new()),
        ZenzaiMode::off(),
        false,
        false,
        TypoCorrectionMode::Automatic,
        None,
    )
}

fn eng(converter: &mut KanaKanjiConverter, ruby: &str, penalty: f32) -> Vec<Candidate> {
    converter.get_english_dictionary_candidates(ruby, count_of(ruby), penalty)
}

fn words_vec(converter: &mut KanaKanjiConverter, prefix: &str) -> Vec<String> {
    texts(&eng(converter, prefix, -5.0))
}

fn words_set(converter: &mut KanaKanjiConverter, prefix: &str) -> HashSet<String> {
    texts(&eng(converter, prefix, -5.0)).into_iter().collect()
}

fn direct(text: &str) -> ComposingText {
    let mut input = ComposingText::default();
    input.insert_str_at_cursor_position(text, &InputStyle::Direct);
    input
}

#[test]
fn test_asymmetric_case_matching_preserves_surface_and_score() {
    with_dictionary(|url| {
        let mut converter = KanaKanjiConverter::with_dictionary_url(url, false);
        let prefix = converter.get_english_dictionary_candidates("Git", 3, -5.0);
        assert_eq!(texts(&prefix), strs(&["GitHub", "GitLab"]));
        assert_eq!(prefix.first().map(|c| c.value), Some(-13.0));
        assert_eq!(
            prefix.first().map(|c| c.composing_count.clone()),
            Some(ComposingCount::InputCount(3))
        );
        assert_eq!(
            prefix
                .first()
                .and_then(|c| c.data.first())
                .map(|d| d.ruby.as_str()),
            Some("GitHub")
        );
        assert_eq!(
            prefix
                .first()
                .and_then(|c| c.data.first())
                .map(DicdataElement::value),
            Some(-8.0)
        );
        assert_eq!(
            texts(&converter.get_english_dictionary_candidates("GitHub", 6, -5.0)),
            strs(&["GitHub"])
        );
        assert_eq!(
            texts(&converter.get_english_dictionary_candidates("git", 3, -5.0)),
            strs(&["GitHub", "github", "GitLab"])
        );
        assert!(
            converter
                .get_english_dictionary_candidates("GIT", 3, -5.0)
                .is_empty()
        );
        assert_eq!(
            texts(&converter.get_english_dictionary_candidates("gi", 2, -5.0)),
            strs(&["GitHub", "github", "GitLab"])
        );
        assert_eq!(
            texts(&converter.get_english_dictionary_candidates("Gi", 2, -5.0)),
            strs(&["GitHub", "GitLab"])
        );
        assert_eq!(
            texts(&converter.get_english_dictionary_candidates("github", 6, -5.0)),
            strs(&["GitHub", "github"])
        );
        assert_eq!(
            texts(&converter.get_english_dictionary_candidates("gitH", 4, -5.0)),
            strs(&["GitHub"])
        );
        assert!(
            converter
                .get_english_dictionary_candidates("gIt", 3, -5.0)
                .is_empty()
        );
        for key in ["", "Git4", "ギット", "café"] {
            assert!(eng(&mut converter, key, -5.0).is_empty());
        }
    });
}

fn user_dictionary_entries(words: &[&str]) -> Vec<DicdataElement> {
    words.iter().map(|w| plain_entry(w, -8.0)).collect()
}

fn english_words(
    store: &mut DicdataStore,
    state: &mut kana_kanji_converter::dictionary_management::dicdata_store_state::DicdataStoreState,
    key: &str,
) -> Vec<String> {
    store
        .get_english_prediction_dicdata(key, state)
        .into_iter()
        .map(|d| d.word)
        .collect()
}

#[test]
fn test_user_and_learned_dictionaries_use_the_same_case_rule() {
    with_dictionary(|url| {
        let map = char_map(url);
        let entries = user_dictionary_entries(&["UserCase", "usercase"]);
        let user_url = url.join("user-dictionary");
        fs::create_dir_all(&user_url).expect("create dir");
        DictionaryBuilder::export_dictionary(&entries, &user_url, "user", false, &map, None)
            .expect("export");
        let mut store = DicdataStore::new(url, false);
        let mut state = store.prepare_state();
        state.update_user_dictionary_url(&user_url, false);
        assert_eq!(
            english_words(&mut store, &mut state, "user")
                .into_iter()
                .collect::<HashSet<_>>(),
            set(&["UserCase", "usercase"])
        );
        assert_eq!(
            english_words(&mut store, &mut state, "User"),
            strs(&["UserCase"])
        );

        state.update_learning_config(LearningConfig {
            learning_type: LearningType::InputAndOutput,
            max_memory_count: 100,
            memory_url: Some(url.to_path_buf()),
        });
        for entry in user_dictionary_entries(&["LearnedWord", "learnedword"]) {
            state.learning_memory_manager.update(&[entry]);
        }
        assert_eq!(
            english_words(&mut store, &mut state, "learned")
                .into_iter()
                .collect::<HashSet<_>>(),
            set(&["LearnedWord", "learnedword"])
        );
        assert_eq!(
            english_words(&mut store, &mut state, "Learned"),
            strs(&["LearnedWord"])
        );
    });
}

#[test]
fn test_branching_search_handles_long_keys_and_bounds_results() {
    with_dictionary(|url| {
        let map = char_map(url);
        let word = "aB".repeat(20);
        let suffixed = format!("{word}Suffix");
        let entries = user_dictionary_entries(&[&word, &suffixed]);
        DictionaryBuilder::export_dictionary(&entries, url, "user", false, &map, None)
            .expect("export");
        let louds = Louds::load_user_dictionary(url).expect("louds");
        let id = |c: &Character| *map.get(c).expect("char id");
        let upper = |c: &Character| {
            let up = swift_utils::character::swift_uppercased(c.as_str());
            Character::new(&up).expect("character")
        };
        let options: Vec<Vec<u8>> = characters(&swift_utils::character::swift_lowercased(&word))
            .iter()
            .map(|c| vec![id(c), id(&upper(c))])
            .collect();
        let exact = louds
            .search_node_index(&characters(&word).iter().map(id).collect::<Vec<u8>>())
            .expect("exact");
        assert_eq!(
            louds.prefix_node_indices_with_options(&options, 1),
            vec![exact]
        );
        assert_eq!(
            louds.prefix_node_indices_with_options(&options, 0),
            Vec::<usize>::new()
        );
        assert!(louds.prefix_node_indices_with_options(&options, 700).len() > 1);
        let mut with_z = options.clone();
        with_z.push(vec![id(&Character::new("z").expect("character"))]);
        assert!(
            louds
                .prefix_node_indices_with_options(&with_z, 700)
                .is_empty()
        );

        let mut memory = TemporalLearningMemoryTrie::new();
        let today =
            kana_kanji_converter::dictionary_management::learning_memory::LearningManager::new(url)
                .today()
                .expect("today");
        for entry in &entries {
            let chars: Vec<u8> = characters(&entry.ruby).iter().map(id).collect();
            memory.memorize(entry, &chars, today);
        }
        assert_eq!(
            memory
                .prefix_match_options(&options, 1)
                .into_iter()
                .map(|d| d.word)
                .collect::<Vec<_>>(),
            vec![word.clone()]
        );
        assert_eq!(
            memory
                .prefix_match_options(&options, 700)
                .into_iter()
                .map(|d| d.word)
                .collect::<HashSet<_>>(),
            entries
                .iter()
                .map(|e| e.word.clone())
                .collect::<HashSet<_>>()
        );
    });
}

#[test]
fn test_alphanumeric_and_hyphenated_dictionary_candidates() {
    with_dictionary(|url| {
        let mut converter = KanaKanjiConverter::with_dictionary_url(url, false);
        assert_eq!(
            words_vec(&mut converter, "gpt-"),
            strs(&["GPT-4", "gpt-4", "GPT-5"])
        );
        assert_eq!(words_vec(&mut converter, "GPT-"), strs(&["GPT-4", "GPT-5"]));
        assert_eq!(
            words_vec(&mut converter, "gpt-4"),
            strs(&["GPT-4", "gpt-4"])
        );
        assert_eq!(words_vec(&mut converter, "GPT-4"), strs(&["GPT-4"]));
        assert_eq!(words_vec(&mut converter, "gpt4"), strs(&["GPT4"]));
        assert_eq!(words_vec(&mut converter, "3"), strs(&["3M", "3M Company"]));
        assert_eq!(words_vec(&mut converter, "3m"), strs(&["3M", "3M Company"]));
        assert_eq!(words_vec(&mut converter, "wi-"), strs(&["Wi-Fi"]));
        assert_eq!(words_vec(&mut converter, "wi-fi"), strs(&["Wi-Fi"]));
        for key in [
            "gpt-3", "123", "123-456", "-GPT", "GPT--", "GPT_", "GPT  ", "WI-FI",
        ] {
            assert!(words_vec(&mut converter, key).is_empty(), "{key}");
        }
        for text in ["gpt-", "gpt-4"] {
            let input = direct(text);
            let result = converter
                .request_candidates(&input, &options(url, PredictionMode::ManualMix, false));
            assert!(
                result
                    .english_prediction_results
                    .iter()
                    .any(|c| c.text == "GPT-4")
            );
        }
    });
}

#[test]
fn test_punctuation_preserves_spelling_and_reaches_prediction() {
    with_dictionary(|url| {
        let mut converter = KanaKanjiConverter::with_dictionary_url(url, false);
        assert_eq!(words_set(&mut converter, "don'"), set(&["don't", "Don't"]));
        assert_eq!(words_set(&mut converter, "Don't"), set(&["Don't"]));
        assert_eq!(words_set(&mut converter, "don’"), set(&["don’t"]));
        assert_eq!(words_set(&mut converter, "i'"), set(&["I'm"]));
        assert_eq!(words_set(&mut converter, "o'r"), set(&["O'Reilly"]));
        assert_eq!(
            words_set(&mut converter, "dogs'"),
            set(&["dogs'", "dogs' food"])
        );
        assert_eq!(words_set(&mut converter, "dogs’"), set(&["dogs’"]));
        assert_eq!(
            words_set(&mut converter, "at&"),
            set(&["AT&T", "AT&T Inc."])
        );
        assert_eq!(words_set(&mut converter, "r&d"), set(&["R&D"]));
        assert_eq!(
            words_set(&mut converter, "u.s."),
            set(&["U.S.", "U.S. Army"])
        );
        assert_eq!(words_set(&mut converter, "node."), set(&["Node.js"]));
        assert_eq!(words_set(&mut converter, "v1."), set(&["v1.2"]));
        for key in [
            "dont",
            "at-t",
            "us",
            "word",
            "&",
            "'",
            "’",
            ".",
            "u..",
            "don’’",
        ] {
            assert!(words_set(&mut converter, key).is_empty(), "{key}");
        }
        for (text, expected) in [
            ("don'", "don't"),
            ("don’", "don’t"),
            ("at&", "AT&T"),
            ("u.s.", "U.S."),
        ] {
            let input = direct(text);
            let result = converter
                .request_candidates(&input, &options(url, PredictionMode::ManualMix, false));
            let candidate = result
                .english_prediction_results
                .iter()
                .find(|c| c.text == expected)
                .expect("candidate");
            assert_eq!(
                candidate.composing_count,
                ComposingCount::InputCount(count_of(text))
            );
            assert_eq!(
                candidate.data.first().map(|d| d.ruby.as_str()),
                Some(expected)
            );
        }
    });
}

#[test]
fn test_space_separated_phrases_preserve_case_and_reach_prediction() {
    with_dictionary(|url| {
        let mut converter = KanaKanjiConverter::with_dictionary_url(url, false);
        assert_eq!(
            words_set(&mut converter, "new"),
            set(&["New York", "new york"])
        );
        assert_eq!(
            words_set(&mut converter, "new "),
            set(&["New York", "new york"])
        );
        assert_eq!(
            words_set(&mut converter, "new y"),
            set(&["New York", "new york"])
        );
        assert_eq!(words_set(&mut converter, "new York"), set(&["New York"]));
        assert_eq!(words_set(&mut converter, "New York"), set(&["New York"]));
        assert_eq!(words_set(&mut converter, "u.s. "), set(&["U.S. Army"]));
        assert_eq!(words_set(&mut converter, "dogs' "), set(&["dogs' food"]));
        assert_eq!(words_set(&mut converter, "at&t "), set(&["AT&T Inc."]));
        assert_eq!(words_set(&mut converter, "3m "), set(&["3M Company"]));
        for key in [
            " new", "new  ", "newyork", "new\t", "new　", "NEW ", "new- ",
        ] {
            assert!(words_set(&mut converter, key).is_empty(), "{key}");
        }
        for (text, expected) in [
            ("new ", "New York"),
            ("new york", "New York"),
            ("u.s. ", "U.S. Army"),
        ] {
            let input = direct(text);
            assert_eq!(input.convert_target(), text);
            let result = converter
                .request_candidates(&input, &options(url, PredictionMode::ManualMix, false));
            let candidate = result
                .english_prediction_results
                .iter()
                .find(|c| c.text == expected)
                .expect("candidate");
            assert_eq!(
                candidate.composing_count,
                ComposingCount::InputCount(count_of(text))
            );
            assert_eq!(
                candidate.data.first().map(|d| d.ruby.as_str()),
                Some(expected)
            );
        }
    });
}

#[test]
fn test_space_separated_user_and_learned_dictionary_entries() {
    with_dictionary(|url| {
        let map = char_map(url);
        let entries = user_dictionary_entries(&["User Phrase", "user phrase"]);
        let user_url = url.join("user-dictionary");
        fs::create_dir_all(&user_url).expect("create dir");
        DictionaryBuilder::export_dictionary(&entries, &user_url, "user", false, &map, None)
            .expect("export");
        let mut store = DicdataStore::new(url, false);
        let mut state = store.prepare_state();
        state.update_user_dictionary_url(&user_url, false);
        assert_eq!(
            english_words(&mut store, &mut state, "user ")
                .into_iter()
                .collect::<HashSet<_>>(),
            set(&["User Phrase", "user phrase"])
        );
        assert_eq!(
            english_words(&mut store, &mut state, "User P"),
            strs(&["User Phrase"])
        );
        state.update_learning_config(LearningConfig {
            learning_type: LearningType::InputAndOutput,
            max_memory_count: 100,
            memory_url: Some(url.to_path_buf()),
        });
        let entry = plain_entry("Learned Phrase", -8.0);
        state.learning_memory_manager.update(&[entry]);
        assert_eq!(
            english_words(&mut store, &mut state, "learned "),
            strs(&["Learned Phrase"])
        );
        assert!(english_words(&mut store, &mut state, "learnedphrase").is_empty());
    });
}

#[test]
fn test_additional_punctuation_preserves_exact_characters() {
    with_dictionary(|url| {
        let mut converter = KanaKanjiConverter::with_dictionary_url(url, false);
        assert_eq!(
            words_set(&mut converter, "yahoo!"),
            set(&["Yahoo!", "yahoo!"])
        );
        assert_eq!(words_set(&mut converter, "Yahoo!"), set(&["Yahoo!"]));
        assert_eq!(words_set(&mut converter, "who?"), set(&["Who?"]));
        assert_eq!(words_set(&mut converter, "hello, "), set(&["Hello, World"]));
        assert_eq!(words_set(&mut converter, "key:"), set(&["Key:Value"]));
        assert_eq!(words_set(&mut converter, "steins;"), set(&["Steins;Gate"]));
        assert_eq!(
            words_set(&mut converter, "key="),
            set(&["key=value", "Key="])
        );
        assert_eq!(words_set(&mut converter, "Key="), set(&["Key="]));
        assert_eq!(words_set(&mut converter, "ready! "), set(&["Ready! Go"]));
        for key in [
            "yahoo?", "yahoo！", "who!", "hello;", "key;", "steins:", "key==", "!", "?", ",", ":",
            ";", "=", "invalid",
        ] {
            assert!(words_set(&mut converter, key).is_empty(), "{key}");
        }
        for (text, expected) in [
            ("yahoo!", "Yahoo!"),
            ("who?", "Who?"),
            ("hello, ", "Hello, World"),
            ("key:", "Key:Value"),
            ("steins;", "Steins;Gate"),
            ("key=", "key=value"),
        ] {
            let input = direct(text);
            let result = converter
                .request_candidates(&input, &options(url, PredictionMode::ManualMix, false));
            let candidate = result
                .english_prediction_results
                .iter()
                .find(|c| c.text == expected)
                .expect("candidate");
            assert_eq!(
                candidate.composing_count,
                ComposingCount::InputCount(count_of(text))
            );
            assert_eq!(
                candidate.data.first().map(|d| d.ruby.as_str()),
                Some(expected)
            );
        }
    });
}

#[test]
fn test_symbols_and_spaces_are_allowed_at_any_position() {
    with_dictionary(|url| {
        let louds = url.join("louds");
        let map = char_map(url);
        let mut words: Vec<String> = [
            ".NET",
            "=LOVE",
            "=love",
            "Yahoo!!",
            " What!? ",
            "Two  Words",
            "R & D",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        words.extend(
            characters("-'’&.!?,:;= ")
                .iter()
                .map(|c| format!("{}Brand", c.as_str())),
        );
        let entries: Vec<DicdataElement> = words.iter().map(|w| plain_entry(w, -8.0)).collect();
        DictionaryBuilder::export_dictionary(&entries, &louds, "", true, &map, None)
            .expect("export");
        let mut converter = KanaKanjiConverter::with_dictionary_url(url, false);
        for word in &words {
            let first: String = characters(word)
                .iter()
                .take(1)
                .map(|c| c.as_str())
                .collect();
            assert!(
                eng(&mut converter, &first, -5.0)
                    .iter()
                    .any(|c| c.text == *word),
                "{word}"
            );
            let key = swift_utils::character::swift_lowercased(word);
            let candidates = eng(&mut converter, &key, -5.0);
            let candidate = candidates.iter().find(|c| c.text == *word).expect(word);
            assert_eq!(
                candidate.data.first().map(|d| d.ruby.as_str()),
                Some(word.as_str())
            );
            let input = direct(&key);
            assert_eq!(input.convert_target(), key);
            let result = converter
                .request_candidates(&input, &options(url, PredictionMode::ManualMix, false));
            let prediction = result
                .english_prediction_results
                .iter()
                .find(|c| c.text == *word)
                .expect(word);
            assert_eq!(
                prediction.composing_count,
                ComposingCount::InputCount(count_of(&key))
            );
        }
        assert_eq!(words_set(&mut converter, "=love"), set(&["=LOVE", "=love"]));
        assert_eq!(words_vec(&mut converter, "=LOVE"), strs(&["=LOVE"]));
        for key in ["NET", "What!?", "Two Words", "Yahoo?", "R&D"] {
            assert!(eng(&mut converter, key, -5.0).is_empty(), "{key}");
        }
    });
}

#[test]
fn test_dictionary_candidates_reach_english_prediction_and_respect_disabled_mode() {
    with_dictionary(|url| {
        let mut converter = KanaKanjiConverter::with_dictionary_url(url, false);
        let input = direct("qzeng");
        let result =
            converter.request_candidates(&input, &options(url, PredictionMode::ManualMix, false));
        assert!(
            result
                .english_prediction_results
                .iter()
                .any(|c| c.text == "QzEnglishFixture")
        );
        assert!(
            !result
                .main_results
                .iter()
                .any(|c| c.text == "QzEnglishFixture")
        );
        let mixed =
            converter.request_candidates(&input, &options(url, PredictionMode::AutoMix, false));
        assert!(
            mixed
                .english_prediction_results
                .iter()
                .any(|c| c.text == "QzEnglishFixture")
        );
        assert!(
            mixed
                .main_results
                .iter()
                .any(|c| c.text == "QzEnglishFixture")
        );
        let disabled =
            converter.request_candidates(&input, &options(url, PredictionMode::Disabled, false));
        assert!(disabled.english_prediction_results.is_empty());
        assert!(
            !disabled
                .main_results
                .iter()
                .any(|c| c.text == "QzEnglishFixture")
        );
    });
}

#[test]
fn test_dictionary_candidates_reach_roman_input_mixing() {
    with_dictionary(|url| {
        let mut converter = KanaKanjiConverter::with_dictionary_url(url, false);
        let mut input = ComposingText::default();
        input.insert_str_at_cursor_position("qzeng", &InputStyle::Roman2Kana);
        let mut request = options(url, PredictionMode::Disabled, true);
        request.keyboard_language = KeyboardLanguage::JaJP;
        let result = converter.request_candidates(&input, &request);
        assert!(
            result
                .main_results
                .iter()
                .any(|c| c.text == "QzEnglishFixture")
        );
    });
}
