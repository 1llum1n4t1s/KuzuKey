//! `Tests/KanaKanjiConverterModuleWithDefaultDictionaryTests/ConverterTests/MozcCommandTests.swift` の移植（4 件）。期待値は元のまま。
//!
//! 対象の `ConverterTests.MozcCommand` はテストファイル側の型なので、ここに同じ型を移した
//! （`ConverterTests.swift` の `testMozcEvaluationData` は macOS/iOS 系限定のため移していない）。

#[derive(Clone, Debug, PartialEq, Eq)]
enum ParseError {
    UnknownCommand(String),
    InvalidCount(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MozcCommand {
    /// 変換に`arg`が現れる
    ConversionMatch,
    /// 変換に`arg`が現れない
    ConversionNotMatch,
    /// n番目までに`arg`が登場
    ConversionExpected { within: isize },
    /// サジェストに`arg`が登場しない
    SuggestionNotExpected,
    /// 予測のn番目までに`arg`が登場（変換評価では対象外）
    PredictionExpected { within: isize },
}

impl MozcCommand {
    fn new(command: &str) -> Result<Self, ParseError> {
        match command {
            "Conversion Match" => Ok(Self::ConversionMatch),
            "Conversion Not Match" => Ok(Self::ConversionNotMatch),
            "Suggestion Not Expected" => Ok(Self::SuggestionNotExpected),
            _ => {
                let parts: Vec<&str> = command.split(' ').collect();
                let (Some(&kind), Some(&"Expected")) = (parts.first(), parts.get(1)) else {
                    return Err(ParseError::UnknownCommand(command.to_owned()));
                };
                if !(parts.len() == 2 || parts.len() == 3)
                    || (kind != "Conversion" && kind != "Prediction")
                {
                    return Err(ParseError::UnknownCommand(command.to_owned()));
                }
                let count = if let Some(raw) = parts.get(2) {
                    match raw.parse::<isize>() {
                        Ok(parsed) if parsed > 0 => parsed,
                        _ => return Err(ParseError::InvalidCount(command.to_owned())),
                    }
                } else {
                    1
                };
                Ok(if kind == "Conversion" {
                    Self::ConversionExpected { within: count }
                } else {
                    Self::PredictionExpected { within: count }
                })
            }
        }
    }

    const fn is_conversion(&self) -> bool {
        match self {
            Self::ConversionMatch | Self::ConversionNotMatch | Self::ConversionExpected { .. } => {
                true
            }
            Self::SuggestionNotExpected | Self::PredictionExpected { .. } => false,
        }
    }

    const fn required_count(&self) -> isize {
        match self {
            Self::ConversionMatch | Self::ConversionNotMatch | Self::SuggestionNotExpected => 1,
            Self::ConversionExpected { within } | Self::PredictionExpected { within } => *within,
        }
    }
}

type TestResult = Result<(), ParseError>;

#[test]
fn test_conversion_commands_and_ranks() -> TestResult {
    assert_eq!(
        MozcCommand::new("Conversion Match")?,
        MozcCommand::ConversionMatch
    );
    assert_eq!(
        MozcCommand::new("Conversion Not Match")?,
        MozcCommand::ConversionNotMatch
    );
    assert_eq!(
        MozcCommand::new("Conversion Expected")?,
        MozcCommand::ConversionExpected { within: 1 }
    );
    for rank in [2, 3, 5, 9, 12, 19, 99, 999] {
        let command = MozcCommand::new(&format!("Conversion Expected {rank}"))?;
        assert_eq!(command, MozcCommand::ConversionExpected { within: rank });
        assert_eq!(command.required_count(), rank);
        assert!(command.is_conversion());
    }
    assert!(MozcCommand::new("Conversion Match")?.is_conversion());
    assert!(MozcCommand::new("Conversion Not Match")?.is_conversion());
    Ok(())
}

#[test]
fn test_prediction_and_suggestion_are_recognized_but_excluded_from_conversion() -> TestResult {
    let command = MozcCommand::new("Prediction Expected 2")?;
    assert_eq!(command, MozcCommand::PredictionExpected { within: 2 });
    assert_eq!(command.required_count(), 2);
    assert!(!command.is_conversion());
    assert_eq!(
        MozcCommand::new("Prediction Expected")?,
        MozcCommand::PredictionExpected { within: 1 }
    );
    assert!(!MozcCommand::new("Suggestion Not Expected")?.is_conversion());

    // スコア集計の対象は変換ケースだけ。予測ケースの追加で分母・比較対象を変えない。
    let commands = [
        "Conversion Match",
        "Prediction Expected 2",
        "Conversion Expected 9",
        "Suggestion Not Expected",
    ]
    .iter()
    .map(|c| MozcCommand::new(c))
    .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        commands
            .into_iter()
            .filter(MozcCommand::is_conversion)
            .collect::<Vec<_>>(),
        vec![
            MozcCommand::ConversionMatch,
            MozcCommand::ConversionExpected { within: 9 }
        ]
    );
    Ok(())
}

#[test]
fn test_unknown_commands_throw_instead_of_crashing_or_being_silently_skipped() {
    for raw in [
        "",
        "Unknown Command",
        "Prediction Unexpected 2",
        "Conversion Expectedness",
        "Conversion Expected 2 extra",
    ] {
        assert_eq!(
            MozcCommand::new(raw),
            Err(ParseError::UnknownCommand(raw.to_owned()))
        );
    }
}

#[test]
fn test_invalid_ranks_throw_instead_of_force_unwrapping() {
    for raw in [
        "Conversion Expected x",
        "Conversion Expected 0",
        "Prediction Expected -1",
        "Conversion Expected ",
        "Conversion Expected 99999999999999999999999999",
    ] {
        assert_eq!(
            MozcCommand::new(raw),
            Err(ParseError::InvalidCount(raw.to_owned()))
        );
    }
}
