//! `Tests/KanaKanjiConverterModuleWithDefaultDictionaryTests/ConverterTests/AncoSessionRequestTests.swift` の移植（3 件）。期待値は元のまま。

use kana_kanji_converter::converter_api::session::{
    AncoSessionRequest, SpecialInput, TypoCorrection,
};

fn decode(command: &str) -> Option<AncoSessionRequest> {
    AncoSessionRequest::decoding(command)
}

fn s(value: &str) -> String {
    value.to_owned()
}

#[test]
fn test_decoding_commands() {
    assert_eq!(decode(":q"), Some(AncoSessionRequest::Quit));
    assert_eq!(
        decode(":ctx 左"),
        Some(AncoSessionRequest::SetContext(s("左")))
    );
    assert_eq!(
        decode(":ip 3 max_entropy=0.5 min_length=2"),
        Some(AncoSessionRequest::PredictInput {
            count: 3,
            max_entropy: Some(0.5),
            min_length: 2
        })
    );
    assert_eq!(
        decode(":tc 3 beam=8 top_k=16"),
        Some(AncoSessionRequest::TypoCorrection(TypoCorrection {
            raw_command: s(":tc 3 beam=8 top_k=16"),
            n_best: 3,
            beam_size: 8,
            top_k: 16,
            max_steps: None,
            alpha: 2.0,
            beta: 3.0,
            gamma: 2.0,
        }))
    );
    assert_eq!(decode(":m -1"), Some(AncoSessionRequest::MoveCursor(-1)));
    assert_eq!(decode(":move 2"), Some(AncoSessionRequest::MoveCursor(2)));
    assert_eq!(decode(":e -1"), Some(AncoSessionRequest::EditSegment(-1)));
    assert_eq!(decode(":edit 3"), Some(AncoSessionRequest::EditSegment(3)));
    assert_eq!(
        decode(":input eot"),
        Some(AncoSessionRequest::SpecialInput(SpecialInput::EndOfText))
    );
    assert_eq!(
        decode(":cfg displayTopN=3"),
        Some(AncoSessionRequest::SetConfig {
            key: s("displayTopN"),
            value: s("3")
        })
    );
    assert_eq!(
        decode(":cfg predictionMode=manualmix"),
        Some(AncoSessionRequest::SetConfig {
            key: s("predictionMode"),
            value: s("manualmix")
        })
    );
    assert_eq!(
        decode(":dump /tmp/history.txt"),
        Some(AncoSessionRequest::DumpHistory(Some(s("/tmp/history.txt"))))
    );
    assert_eq!(decode(":2"), Some(AncoSessionRequest::SelectCandidate(2)));
    assert_eq!(decode("かな"), Some(AncoSessionRequest::Input(s("かな"))));
}

#[test]
fn test_decoding_invalid_commands() {
    assert_eq!(decode(":input unknown"), None);
    assert_eq!(decode(":invalid"), None);
    assert_eq!(decode(":cfg"), None);
    assert_eq!(decode(":cfg broken"), None);
    assert_eq!(decode(":move nope"), None);
    assert_eq!(decode(":edit"), None);
}

#[test]
fn test_encoded_command_round_trip() {
    let commands = vec![
        AncoSessionRequest::Quit,
        AncoSessionRequest::DeleteBackward,
        AncoSessionRequest::ClearComposition,
        AncoSessionRequest::NextPage,
        AncoSessionRequest::Save,
        AncoSessionRequest::PredictInput {
            count: 3,
            max_entropy: Some(0.5),
            min_length: 2,
        },
        AncoSessionRequest::Help,
        AncoSessionRequest::TypoCorrection(TypoCorrection {
            raw_command: s(":tc 3 beam=8"),
            n_best: 3,
            beam_size: 8,
            top_k: 100,
            max_steps: None,
            alpha: 2.0,
            beta: 3.0,
            gamma: 2.0,
        }),
        AncoSessionRequest::MoveCursor(-1),
        AncoSessionRequest::EditSegment(2),
        AncoSessionRequest::SetConfig {
            key: s("displayTopN"),
            value: s("3"),
        },
        AncoSessionRequest::SetConfig {
            key: s("predictionMode"),
            value: s("manualmix"),
        },
        AncoSessionRequest::SetContext(s("左")),
        AncoSessionRequest::SpecialInput(SpecialInput::EndOfText),
        AncoSessionRequest::DumpHistory(Some(s("/tmp/history.txt"))),
        AncoSessionRequest::DumpHistory(None),
        AncoSessionRequest::SelectCandidate(2),
        AncoSessionRequest::Input(s("かな")),
    ];
    for command in commands {
        assert_eq!(
            AncoSessionRequest::decoding(&command.encoded_command()),
            Some(command)
        );
    }
}
