//! 確定済みの文字列（再変換の対象）を、文節ごとの表記と読みに分ける。

use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::time::Duration;

use swift_utils::string_utils::StringUtils;
use unicode_normalization::UnicodeNormalization;
use windows::core::HSTRING;
use windows::Globalization::JapanesePhoneticAnalyzer;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_SINGLETHREADED};

/// `JapanesePhoneticAnalyzer` が扱える上限（UTF-16 の単位数）。超えると空が返る
const MAX_LENGTH: usize = 99;
/// 推定を待つ時間。通常は初回で 0.1 秒ほど
const TIMEOUT: Duration = Duration::from_secs(2);

/// 文節。`text` は元の文字列の部分、`reading` はひらがなの読み。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub text: String,
    pub reading: String,
}

/// 推定した語。
struct Word {
    display: String,
    yomi: String,
    phrase_start: bool,
}

type Request = (String, Sender<Option<Vec<Word>>>);

/// `text` を文節に分ける。変換できないときは None。
/// 推定が終わるまで呼んだスレッドを止めるので、非同期の処理からは `spawn_blocking` の中で呼ぶ。
pub fn analyze(text: &str) -> Option<Vec<Segment>> {
    if text.is_empty()
        || text.encode_utf16().count() > MAX_LENGTH
        || text.contains(['\r', '\n', '\t', '\0', '\u{FFFC}', '\u{FFFD}'])
    {
        return None;
    }
    segments(text, &words(text)?)
}

/// 推定のスレッドに依頼して、語の列を受け取る。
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
        // 返らない（終わった）スレッドは捨てて、次の依頼は新しいスレッドで行う
        shared::log_error!("The reading analyzer did not answer");
        *ANALYZER.lock().ok()? = None;
    }
    answer?
}

/// 推定のスレッドを作る。推定は MTA（tokio のスレッド）では失敗するので、STA の専用のスレッドで行う。
/// エラーのログには、利用者の文書の文字列を入れない。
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
                // 依頼した側がいなくなっていれば、結果は捨てる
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

/// 語の列を文節にまとめる。元の文字列と対応が取れなければ、全体を 1 文節にする。
/// 読みの無い文節があれば None。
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

/// 語の表記（`DisplayText`）は全角にそろうなど元と違うことがあるので、元の文字列を先頭から、
/// NFKC が語の表記の NFKC と同じになる最短の長さずつ切り分ける。切り分けられなければ None。
fn phrases(text: &str, words: &[Word]) -> Option<Vec<Segment>> {
    let mut rest = text;
    let mut segments: Vec<Segment> = Vec::new();
    for word in words {
        let target: String = word.display.nfkc().collect();
        let (surface, after) = rest
            .char_indices()
            .map(|(start, c)| rest.split_at(start + c.len_utf8()))
            .find(|(head, _)| head.nfkc().eq(target.chars()))?;
        match segments.last_mut() {
            Some(last) if !word.phrase_start => {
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

/// 読みを、入力中の読みの形（ひらがなと半角の英数字）にする。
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
