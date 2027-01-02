use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::time::Duration;

use swift_utils::character_count;
use swift_utils::string_utils::StringUtils;
use unicode_normalization::UnicodeNormalization;
use windows::core::HSTRING;
use windows::Globalization::JapanesePhoneticAnalyzer;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_SINGLETHREADED};

const MAX_LENGTH: usize = 99;
const TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    pub reading: String,
}

struct Word {
    display: String,
    yomi: String,
    phrase_start: bool,
}

type Request = (String, Sender<Option<Vec<Word>>>);

pub fn analyze(text: &str) -> Option<Vec<Segment>> {
    if text.is_empty()
        || text.encode_utf16().count() > MAX_LENGTH
        || text.contains(['\r', '\n', '\t', '\0', '\u{FFFC}', '\u{FFFD}'])
    {
        return None;
    }
    segments(text, &words(text)?)
}

fn words(text: &str) -> Option<Vec<Word>> {
    static ANALYZER: Mutex<Option<Sender<Request>>> = Mutex::new(None);
    let sender = {
        let mut analyzer = ANALYZER.lock().ok()?;
        if analyzer.is_none() {
            *analyzer = start_analyzer();
        }
        analyzer.clone()?
    };
    let (reply, result) = mpsc::channel();
    let answer = sender
        .send((text.to_string(), reply))
        .ok()
        .and_then(|()| result.recv_timeout(TIMEOUT).ok());
    if answer.is_none() {
        shared::log_error!("The reading analyzer did not answer");
        *ANALYZER.lock().ok()? = None;
    }
    answer?
}

fn start_analyzer() -> Option<Sender<Request>> {
    let (sender, requests) = mpsc::channel::<Request>();
    let spawned = std::thread::Builder::new()
        .name("phonetic-analyzer".to_string())
        .spawn(move || {
            // SAFETY: このスレッドで最初の、1 回だけの初期化。スレッドは終了まで使い続ける
            if let Err(error) = unsafe { RoInitialize(RO_INIT_SINGLETHREADED) } {
                shared::log_error!("Failed to initialize WinRT: {:?}", error.code());
                return;
            }
            for (text, reply) in requests {
                let words = get_words(&text).map_err(|error| {
                    shared::log_error!("Failed to analyze the reading: {:?}", error.code());
                });
                let _ = reply.send(words.ok());
            }
        });
    match spawned {
        Ok(_) => Some(sender),
        Err(error) => {
            shared::log_error!("Failed to start the analyzer thread: {error}");
            None
        }
    }
}

fn get_words(text: &str) -> windows::core::Result<Vec<Word>> {
    JapanesePhoneticAnalyzer::GetWords(&HSTRING::from(text))?
        .into_iter()
        .map(|word| {
            Ok(Word {
                display: word.DisplayText()?.to_string_lossy(),
                yomi: word.YomiText()?.to_string_lossy(),
                phrase_start: word.IsPhraseStart()?,
            })
        })
        .collect()
}

fn segments(text: &str, words: &[Word]) -> Option<Vec<Segment>> {
    let mut segments = phrases(text, words).unwrap_or_else(|| {
        vec![Segment {
            text: text.to_string(),
            reading: words.iter().map(|word| word.yomi.as_str()).collect(),
        }]
    });
    for segment in &mut segments {
        segment.reading = typed_form(&segment.reading);
    }
    segments
        .iter()
        .all(|segment| !segment.reading.is_empty())
        .then_some(segments)
}

fn phrases(text: &str, words: &[Word]) -> Option<Vec<Segment>> {
    let mut rest = text;
    let mut segments: Vec<Segment> = Vec::new();
    let length = character_count(text);
    for word in words {
        let inside_character =
            character_count(&text[..text.len() - rest.len()]) + character_count(rest) != length;
        let target: String = word.display.nfkc().collect();
        let (surface, after) = rest
            .char_indices()
            .map(|(start, c)| rest.split_at(start + c.len_utf8()))
            .find(|(head, _)| head.nfkc().eq(target.chars()))?;
        match segments.last_mut() {
            Some(last) if !word.phrase_start || inside_character => {
                last.text.push_str(surface);
                last.reading.push_str(&word.yomi);
            }
            _ => segments.push(Segment {
                text: surface.to_string(),
                reading: word.yomi.clone(),
            }),
        }
        rest = after;
    }
    rest.is_empty().then_some(segments)
}

fn typed_form(yomi: &str) -> String {
    yomi.to_hiragana()
        .chars()
        .map(|c| match c {
            '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ' => {
                char::from_u32(u32::from(c) - 0xFEE0).unwrap_or(c)
            }
            _ => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grapheme_is_not_split_into_segments() {
        let word = |display: &str, yomi: &str| Word {
            display: display.to_string(),
            yomi: yomi.to_string(),
            phrase_start: true,
        };
        let words = [
            word("👍", "👍"),
            word("\u{1F3FB}", "\u{1F3FB}"),
            word("好き", "すき"),
        ];
        let segments = segments("👍\u{1F3FB}好き", &words).unwrap();
        let pairs: Vec<_> = segments
            .iter()
            .map(|segment| (segment.text.as_str(), segment.reading.as_str()))
            .collect();
        assert_eq!(pairs, [("👍\u{1F3FB}", "👍\u{1F3FB}"), ("好き", "すき")]);
    }
}
