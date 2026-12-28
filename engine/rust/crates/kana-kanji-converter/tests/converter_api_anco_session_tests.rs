//! `Tests/KanaKanjiConverterModuleWithDefaultDictionaryTests/ConverterTests/AncoSessionTests.swift` の移植（10 件）。期待値は元のまま。
//!
//! 元の `AncoSession(defaultDictionaryRequestOptions:)`・`TextReplacer.withDefaultEmojiDictionary()` は、
//! 標準辞書・絵文字辞書（Windows では `emoji_all_E16.0.txt`）の場所を直接渡して再現する。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use kana_kanji_converter::converter_api::convert_request_options::{
    Metadata, TypoCorrectionMode, ZenzaiMode, ZenzaiV3DependentMode, ZenzaiVersionDependentMode,
};
use kana_kanji_converter::converter_api::replacer::TextReplacer;
use kana_kanji_converter::converter_api::session::anco_session::Action;
use kana_kanji_converter::converter_api::session::{
    AncoSession, AncoSessionRequest, TypoCorrection,
};
use kana_kanji_converter::converter_api::special_conversion::SpecialCandidateProvider;
use kana_kanji_converter::converter_api::{
    Candidate, ConvertRequestOptions, KanaKanjiConverter, KeyboardLanguage, PredictionMode,
};
use kana_kanji_converter::dictionary_management::learning_type::LearningType;
use kana_kanji_converter::input_management::{ComposingText, InputStyle};
use swift_utils::characters;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn storage(sub: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Sources/KanaKanjiConverterModuleWithDefaultDictionary")
        .join(sub)
}

fn temp_path() -> PathBuf {
    std::env::temp_dir().join(format!(
        "AncoSessionTests-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ))
}

fn emoji_replacer() -> TextReplacer {
    TextReplacer::new(|| {
        storage("azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E16.0.txt")
    })
}

fn default_options() -> ConvertRequestOptions {
    options_with(LearningType::Nothing, PathBuf::new(), ZenzaiMode::off())
}

fn options_with(
    learning_type: LearningType,
    memory_directory_url: PathBuf,
    zenzai_mode: ZenzaiMode,
) -> ConvertRequestOptions {
    ConvertRequestOptions::new(
        10,
        PredictionMode::AutoMix,
        PredictionMode::Disabled,
        KeyboardLanguage::JaJP,
        false,
        false,
        false,
        learning_type,
        65536,
        false,
        memory_directory_url,
        PathBuf::new(),
        emoji_replacer(),
        Some(KanaKanjiConverter::default_special_candidate_providers()),
        zenzai_mode,
        false,
        false,
        TypoCorrectionMode::Automatic,
        Some(Metadata::new("anco test")),
    )
}

fn make_session(request_options: ConvertRequestOptions) -> AncoSession {
    AncoSession::new(
        KanaKanjiConverter::with_dictionary_url(
            &storage("azooKey_dictionary_storage/Dictionary"),
            false,
        ),
        request_options,
        InputStyle::Direct,
        1,
        "main",
        false,
        &[],
    )
}

fn set_config(key: &str, value: &str) -> AncoSessionRequest {
    AncoSessionRequest::SetConfig {
        key: key.to_owned(),
        value: value.to_owned(),
    }
}

fn input(text: &str) -> AncoSessionRequest {
    AncoSessionRequest::Input(text.to_owned())
}

fn character_count(text: &str) -> isize {
    isize::try_from(characters(text).len()).unwrap_or(isize::MAX)
}

#[test]
fn test_execute_direct_input_updates_composition() {
    let mut session = make_session(default_options());

    let result = session.execute(input("あずーきー")).expect("execute");

    assert_eq!(result.action, Action::CandidatesUpdated);
    assert_eq!(result.executed_command, input("あずーきー"));
    assert_eq!(result.composing_text.convert_target(), "あずーきー");
    assert_eq!(session.composing_text().convert_target(), "あずーきー");
    assert_eq!(
        result.candidates.first().map(|c| c.text.as_str()),
        Some("azooKey")
    );
    assert_eq!(session.page(), 0);
}

#[test]
fn test_context_and_clear_commands_update_state() {
    let mut session = make_session(default_options());

    session
        .execute(AncoSessionRequest::SetContext("左".to_owned()))
        .expect("execute");
    let result = session
        .execute(AncoSessionRequest::ClearComposition)
        .expect("execute");

    assert_eq!(session.left_side_context(), "");
    assert!(session.composing_text().is_empty());
    assert_eq!(result.action, Action::StateCleared);
    assert_eq!(result.message.as_deref(), Some("composition is stopped"));
}

#[test]
fn test_dump_command_writes_history() {
    let mut session = make_session(default_options());
    let directory = temp_path();
    fs::create_dir_all(&directory).expect("create dir");
    let history_url = directory.join("history.txt");

    session
        .execute(set_config("displayTopN", "3"))
        .expect("execute");
    session
        .execute(set_config("inputStyle", "roman2kana"))
        .expect("execute");
    session.record_history(AncoSessionRequest::TypoCorrection(TypoCorrection {
        raw_command: ":tc 3 beam=8".to_owned(),
        n_best: 3,
        beam_size: 8,
        top_k: 100,
        max_steps: None,
        alpha: 2.0,
        beta: 3.0,
        gamma: 2.0,
    }));
    session.execute(input("あずーきー")).expect("execute");
    session
        .execute(AncoSessionRequest::DumpHistory(Some(
            history_url.to_string_lossy().into_owned(),
        )))
        .expect("execute");

    let content = fs::read_to_string(&history_url).expect("read");
    let _ = fs::remove_dir_all(&directory);
    assert_eq!(
        content,
        [
            ":cfg displayTopN=1",
            ":cfg view=main",
            ":cfg inputStyle=direct",
            ":cfg onlyWholeConversion=false",
            ":cfg predictionMode=automix",
            ":cfg zenzai.inferenceLimit=10",
            ":cfg zenzai.requestRichCandidates=false",
            ":cfg zenzai.experimentalPredictiveInput=false",
            ":cfg zenzai.profile=",
            ":cfg zenzai.topic=",
            ":cfg zenzai.rightContext=",
            ":cfg zenzai.alignmentSeparator=false",
            ":cfg displayTopN=3",
            ":cfg inputStyle=roman2kana",
            ":tc 3 beam=8",
            "あずーきー"
        ]
        .join("\n")
    );
}

/// 変換に渡った設定を記録する。
#[derive(Default)]
struct OptionsRecorder(Mutex<Option<ConvertRequestOptions>>);

impl SpecialCandidateProvider for OptionsRecorder {
    #[expect(
        clippy::expect_used,
        reason = "テストの記録。ロックが壊れていたらテストが失敗してよい"
    )]
    fn provide_candidates(
        &self,
        _converter: &KanaKanjiConverter,
        _input_data: &ComposingText,
        options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        let mut options = options.clone();
        options.special_candidate_providers.clear();
        *self.0.lock().expect("lock") = Some(options);
        Vec::new()
    }
}

fn recording_session(
    mut request_options: ConvertRequestOptions,
) -> (AncoSession, Arc<OptionsRecorder>) {
    let recorder = Arc::new(OptionsRecorder::default());
    request_options.special_candidate_providers = vec![recorder.clone()];
    (make_session(request_options), recorder)
}

#[test]
fn test_cfg_updates_session_state() {
    let (mut session, recorder) = recording_session(default_options());

    for (key, value) in [
        ("displayTopN", "3"),
        ("inputStyle", "roman2kana"),
        ("predictionMode", "manualmix"),
    ] {
        let result = session.execute(set_config(key, value)).expect("execute");
        assert_eq!(result.action, Action::ConfigUpdated);
    }
    session.execute(input("k")).expect("execute");
    let result = session.execute(input("a")).expect("execute");

    assert_eq!(result.composing_text.convert_target(), "か");
    assert_eq!(result.displayed_candidates.len(), 3);
    let options = recorder.0.lock().expect("lock").take().expect("options");
    assert_eq!(
        options.require_japanese_prediction,
        PredictionMode::ManualMix
    );

    // 全体変換だけにすると、読みの一部だけの候補が消え、特殊変換も呼ばれない
    let readings = |session: &mut AncoSession| -> Vec<String> {
        session
            .execute(input("あずーきー"))
            .expect("execute")
            .candidates
            .iter()
            .map(|c| c.data.iter().map(|d| d.ruby.as_str()).collect())
            .collect()
    };
    let (mut session, _) = recording_session(default_options());
    assert!(readings(&mut session).iter().any(|r| r != "アズーキー"));

    let (mut session, recorder) = recording_session(default_options());
    let whole = session
        .execute(set_config("onlyWholeConversion", "true"))
        .expect("execute");
    assert_eq!(whole.action, Action::ConfigUpdated);
    let whole_readings = readings(&mut session);
    assert!(!whole_readings.is_empty());
    assert!(whole_readings.iter().all(|r| r == "アズーキー"));
    assert!(recorder.0.lock().expect("lock").is_none());
}

#[test]
fn test_cfg_updates_zenzai_config() {
    let (mut session, recorder) = recording_session(options_with(
        LearningType::Nothing,
        PathBuf::new(),
        ZenzaiMode::on(
            PathBuf::from("/tmp/zenz.gguf"),
            12,
            false,
            None,
            ZenzaiVersionDependentMode::V3(ZenzaiV3DependentMode::default()),
        ),
    ));

    for (key, value) in [
        ("zenzai.inferenceLimit", "24"),
        ("zenzai.requestRichCandidates", "true"),
        ("zenzai.experimentalPredictiveInput", "true"),
        ("zenzai.profile", "developer"),
        ("zenzai.topic", "swift"),
        ("zenzai.rightContext", "を取る"),
        ("zenzai.alignmentSeparator", "true"),
    ] {
        session.execute(set_config(key, value)).expect("execute");
    }
    session.execute(input("a")).expect("execute");

    let options = recorder.0.lock().expect("lock").take().expect("options");
    assert_eq!(options.zenzai_mode.inference_limit, 24);
    assert!(options.zenzai_mode.request_rich_candidates);
    assert!(options.experimental_zenzai_predictive_input);
    let ZenzaiVersionDependentMode::V3(mode) = options.zenzai_mode.version_dependent_mode else {
        panic!("V3 のままのはず");
    };
    assert_eq!(mode.profile.as_deref(), Some("developer"));
    assert_eq!(mode.topic.as_deref(), Some("swift"));
    assert_eq!(mode.right_side_context.as_deref(), Some("を取る"));
    assert!(mode.enable_alignment_separator);
}

#[test]
fn test_switching_to_prediction_view_immediately_returns_prediction_candidates() {
    let mut session = make_session(default_options());
    session
        .execute(set_config("inputStyle", "roman2kana"))
        .expect("execute");

    for text in [
        "a", "i", "u", "e", "o", "k", "a", "k", "i", "k", "u", "k", "e",
    ] {
        session.execute(input(text)).expect("execute");
    }

    let result = session
        .execute(set_config("view", "prediction"))
        .expect("execute");

    assert_eq!(result.action, Action::ConfigUpdated);
    assert!(
        result
            .displayed_candidates
            .iter()
            .any(|c| c.text == "あいうえおかきくけこ"),
        "expected view switch to immediately expose prediction candidates, got: {:?}",
        result
            .displayed_candidates
            .iter()
            .map(|c| c.text.clone())
            .collect::<Vec<_>>()
    );
}

#[test]
fn test_move_cursor_allows_partial_commit_of_prefix_candidate() {
    let mut session = make_session(default_options());

    session.execute(input("あずーきーは")).expect("execute");
    let move_result = session
        .execute(AncoSessionRequest::MoveCursor(-1))
        .expect("execute");

    assert_eq!(move_result.composing_text.convert_target(), "あずーきーは");
    assert_eq!(
        move_result.composing_text.convert_target_cursor_position(),
        character_count("あずーきー")
    );

    let Some(azoo_key_index) = move_result
        .candidates
        .iter()
        .position(|c| c.text == "azooKey")
    else {
        panic!(
            "expected azooKey candidate in {:?}",
            move_result
                .candidates
                .iter()
                .map(|c| c.text.clone())
                .collect::<Vec<_>>()
        );
    };

    let commit_result = session
        .execute(AncoSessionRequest::SelectCandidate(
            isize::try_from(azoo_key_index).expect("index"),
        ))
        .expect("execute");

    assert_eq!(commit_result.message.as_deref(), Some("Submit azooKey"));
    assert_eq!(session.left_side_context(), "azooKey");
    assert_eq!(session.composing_text().convert_target(), "は");
    assert_eq!(session.composing_text().convert_target_cursor_position(), 1);
}

#[test]
fn test_move_cursor_can_split_left_context_into_right_context() {
    let mut session = make_session(default_options());

    session
        .execute(AncoSessionRequest::SetContext(
            "ご飯を食べるはし".to_owned(),
        ))
        .expect("execute");
    let result = session
        .execute(AncoSessionRequest::MoveCursor(-2))
        .expect("execute");

    assert_eq!(result.left_side_context, "ご飯を食べる");
    assert_eq!(result.right_side_context, "はし");
    assert_eq!(result.composing_text.convert_target(), "");
    assert_eq!(result.composing_text.convert_target_cursor_position(), 0);
}

#[test]
fn test_edit_segment_moves_cursor_and_refreshes_prefix_candidates() {
    let mut session = make_session(default_options());

    session.execute(input("あずーきーは")).expect("execute");
    let result = session
        .execute(AncoSessionRequest::EditSegment(-1))
        .expect("execute");

    assert_eq!(
        result.composing_text.convert_target_cursor_position(),
        character_count("あずーきー")
    );
    assert!(
        result.candidates.iter().any(|c| c.text == "azooKey"),
        "expected prefix candidates for azooKey, got: {:?}",
        result
            .candidates
            .iter()
            .map(|c| c.text.clone())
            .collect::<Vec<_>>()
    );
}
