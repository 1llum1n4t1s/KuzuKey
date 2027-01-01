//! 文を丸ごと変換するモデル Mitsume v1 を動かす（docs/agents/mitsume-model.md）。
//!
//! 小さいモデル（nano）で変換し、1 位と 2 位の点差が小さいときだけ、大きいモデル（medium）で変換し直す。打鍵ごとの
//! 変換では、点差の条件を厳しくし、medium の逆向きの計算を省いて速くする。medium は裏で読み込み、読み終わるまでは
//! nano だけで変換する。しばらく変換しなければ medium を手放し、次に変換するときに読み直す。

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use kana_kanji_converter::conversion_algorithms::zenzai::{
    Sentence, SentenceModel, SentenceModelRef, SentenceRequest, SentenceWord, UserWord,
};
use mitsume_core::user_lexicon::{Entry, Kind, Scoring, UserLexicon};
use mitsume_ggml::{DeviceMode, GgmlRuntime, QuantMode, RuntimeOptions};

use crate::idle_release::IdleRelease;
use crate::neural_model;

/// nano の 1 位と 2 位の点差がこれより小さければ、medium で変換し直す
const ESCALATION_MARGIN: f32 = 2.0;
/// 打鍵ごとの変換での `ESCALATION_MARGIN`
const KEYSTROKE_ESCALATION_MARGIN: f32 = 1.0;
const GUIDED_READING: usize = 16;
const GUIDED_ESCALATION_MARGIN: f32 = 2.5;
const OVERTURNING_MARGIN: f32 = 0.5;

/// 学習した語のうち、文の変換に使う読みの長さ。これより短い語は、同じ読みの別の語（「杯」と「はい」など）を巻き込む
const LEARNED_READING: usize = 3;

/// 利用者の語の点数は、この値に「回数 + 1」の対数を掛けたものになる。`bonus` の点数を回数に直して渡す
const BONUS_PER_LOG_COUNT: f32 = 0.25;

/// 変換しない時間がこれだけ続いたら、medium のメモリ（約 470 MB）を返す
const RELEASE_AFTER: Duration = Duration::from_secs(300);

struct Runtime {
    runtime: GgmlRuntime,
    /// 前向きの計算の点差がこれより小さいときに、逆向きの計算もする。利用者が求めた変換と、打鍵ごとの変換の値
    reverse_gates: [Option<f32>; 2],
    user_words: Vec<UserWord>,
}

impl Runtime {
    fn open(model: &Path, shared: &Path, reverse_on_keystroke: bool) -> Result<Self, String> {
        let options = RuntimeOptions {
            device: DeviceMode::Cpu,
            lm_quant: QuantMode::Q8_0,
            ..RuntimeOptions::default()
        };
        let mut runtime = Self {
            runtime: GgmlRuntime::open(model, shared, options)?,
            reverse_gates: [None; 2],
            user_words: Vec::new(),
        };
        let gate = runtime.runtime.set_rev_gate(None);
        runtime.reverse_gates = [
            gate,
            if reverse_on_keystroke {
                gate
            } else {
                Some(0.0)
            },
        ];
        runtime.runtime.set_rev_gate(gate);
        runtime.runtime.engine.set_user_scoring(Scoring {
            a: 0.0,
            b: BONUS_PER_LOG_COUNT,
            half_life_days: 0.0,
        });
        runtime.runtime.convert("", "あたためる", 2)?;
        Ok(runtime)
    }

    /// よい順の文と、1 位と 2 位の点差。
    ///
    /// 学習した語は、それなしで変換した文の、語の切れ目にちょうど合うものだけを足して変換し直す。初めから足すと、
    /// 覚えた短い語が、その読みを含むだけの別の文の区切りまで変える。
    fn convert(&mut self, request: &SentenceRequest<'_>) -> Result<(Vec<Sentence>, f32), String> {
        let (learned, mut words): (Vec<UserWord>, Vec<UserWord>) = request
            .user_words
            .iter()
            .cloned()
            .partition(|word| !word.registered);
        let converted = self.convert_with(request, &words)?;
        let Some(best) = converted.0.first().filter(|_| !learned.is_empty()) else {
            return Ok(converted);
        };
        let spans = spans(best);
        let fitting: Vec<&UserWord> = learned
            .iter()
            .filter(|word| word.reading.chars().count() >= LEARNED_READING)
            .filter(|word| spans.iter().any(|(reading, _)| *reading == word.reading))
            .collect();
        let respells = fitting.iter().any(|word| {
            spans
                .iter()
                .any(|(reading, text)| *reading == word.reading && *text != word.word)
        });
        if !respells {
            return Ok(converted);
        }
        words.extend(fitting.into_iter().cloned());
        self.convert_with(request, &words)
    }

    fn convert_with(
        &mut self,
        request: &SentenceRequest<'_>,
        user_words: &[UserWord],
    ) -> Result<(Vec<Sentence>, f32), String> {
        if self.user_words != user_words {
            // LM のキャッシュは語の表記で照合するので、消さなくてよい
            self.runtime.engine.set_user_lexicon(lexicon(user_words));
            self.user_words = user_words.to_vec();
        }
        let [thorough, keystroke] = self.reverse_gates;
        self.runtime.set_rev_gate(if request.thorough {
            thorough
        } else {
            keystroke
        });
        let (candidates, conversion) =
            self.runtime
                .convert(request.left_context, request.reading, request.limit)?;
        let margin = match candidates.as_slice() {
            [first, second, ..] => first.score - second.score,
            _ => f32::INFINITY,
        };
        let reading: Vec<char> = request.reading.chars().collect();
        let mut sentences: Vec<Sentence> = Vec::new();
        for candidate in &candidates {
            let sentence: Option<Sentence> = candidate
                .path
                .iter()
                .map(|&edge| {
                    let (start, end, word) = conversion.edge_info(edge);
                    let reading: String = reading.get(start..end)?.iter().collect();
                    let word = spelled(&reading, word, request.user_words);
                    Some(SentenceWord { reading, word })
                })
                .collect();
            if let Some(mut sentence) = sentence {
                add_okurigana(&mut sentence, request.user_words);
                if !sentences.contains(&sentence) {
                    sentences.push(sentence);
                }
            }
        }
        Ok((sentences, margin))
    }
}

/// 文の中で続く語をつないだ、読みと表記の組のすべて
fn spans(sentence: &Sentence) -> Vec<(String, String)> {
    let mut spans = Vec::new();
    for start in 0..sentence.len() {
        let (mut reading, mut text) = (String::new(), String::new());
        for word in sentence.iter().skip(start) {
            reading.push_str(&word.reading);
            text.push_str(&word.word);
            spans.push((reading.clone(), text.clone()));
        }
    }
    spans
}

/// 「始（はじめ）」のような名前の漢字 1 字に「ます」が続く文は、送り仮名を補って「始めます」にする。
/// モデルの辞書には読みと漢字だけがあり、名前と動詞を見分けないため。
fn add_okurigana(sentence: &mut Sentence, user_words: &[UserWord]) {
    for index in 1..sentence.len() {
        let following: String = sentence[index..]
            .iter()
            .map(|word| word.word.as_str())
            .collect();
        // 「ますます」と、「まし」（「ましな」「ましだ」）は動詞に続く「ます」ではない
        let follows = !following.starts_with("ますます")
            && ["ます", "ました", "まして", "ましょ", "ませ"]
                .iter()
                .any(|ending| following.starts_with(ending));
        let stem = &mut sentence[index - 1];
        let registered = user_words
            .iter()
            .any(|user| user.reading == stem.reading && user.word == stem.word);
        let kanji = matches!(
            stem.word.chars().collect::<Vec<_>>().as_slice(),
            ['一'..='龯']
        );
        // 「見ます」「出ます」のように、読みが 1 字なら送り仮名は無い
        if !follows || registered || !kanji || stem.reading.chars().count() < 2 {
            continue;
        }
        // 「ます」の前の動詞は、い段かえ段で終わる
        if let Some(okurigana) = stem.reading.chars().last() {
            if "いきぎしじちぢにひびみりえけげせぜてでねへべめれ".contains(okurigana)
            {
                stem.word.push(okurigana);
            }
        }
    }
}

/// 数字・記号・英字だけの読みは打ったままにし、英数字は半角にする（幅は `engine` が打ち方と設定で決める）。
fn spelled(reading: &str, word: &str, user_words: &[UserWord]) -> String {
    if user_words
        .iter()
        .any(|user| user.reading == reading && user.word == word)
    {
        return word.to_string();
    }
    if !reading.chars().any(|c| matches!(c, 'ぁ'..='ゖ')) {
        return reading.to_string();
    }
    word.chars()
        .map(|c| match c {
            '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ' => {
                char::from_u32(u32::from(c) - 0xFEE0).unwrap_or(c)
            }
            _ => c,
        })
        .collect()
}

fn lexicon(words: &[UserWord]) -> UserLexicon {
    let mut lexicon = UserLexicon::new();
    for word in words {
        // 長すぎる読みなど、渡せない語は変換辞書の候補にだけ出る
        let _ = lexicon.add(Entry {
            reading: word.reading.clone(),
            surface: word.word.clone(),
            kind: Kind::Noun,
            count: ((bonus(word) / BONUS_PER_LOG_COUNT).exp() - 1.0).round() as u32,
            last_selected: None,
        });
    }
    lexicon
}

/// 利用者の語に上乗せする点数
fn bonus(word: &UserWord) -> f32 {
    if word.registered && word.reading.chars().count() <= 2 {
        2.0
    } else {
        4.0
    }
}

pub struct Mitsume {
    fast: Mutex<Runtime>,
    accurate: IdleRelease<Mutex<Runtime>>,
    /// 読み込んだときのファイル
    stamp: Vec<Option<(u64, SystemTime)>>,
}

impl std::fmt::Debug for Mitsume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mitsume").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 失敗と panic は記録して、変換辞書だけの変換に任せる。
fn run(runtime: &Mutex<Runtime>, request: &SentenceRequest<'_>) -> Option<(Vec<Sentence>, f32)> {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut runtime = lock(runtime);
        let result = runtime.convert(request);
        if result.is_err() {
            runtime.runtime.clear_cache();
        }
        result
    }));
    match result {
        Ok(Ok(converted)) => Some(converted),
        Ok(Err(_)) => {
            shared::log_error!("The sentence model failed to convert");
            None
        }
        Err(_) => {
            shared::log_error!("The sentence model panicked");
            lock(runtime).runtime.clear_cache();
            None
        }
    }
}

impl Mitsume {
    fn open(directory: &Path) -> Result<Self, String> {
        let stamp = neural_model::stamp(directory);
        let fast = Runtime::open(&directory.join("nano"), directory, true)?;
        let directory = directory.to_path_buf();
        let accurate = IdleRelease::new(RELEASE_AFTER, move || {
            match Runtime::open(&directory.join("medium"), &directory, false) {
                Ok(runtime) => Some(Mutex::new(runtime)),
                Err(error) => {
                    shared::log_error!("Failed to load the large sentence model: {error}");
                    neural_model::distrust(&directory);
                    None
                }
            }
        });
        accurate.get();
        Ok(Self {
            fast: Mutex::new(fast),
            accurate,
            stamp,
        })
    }

    /// medium の読み込みを待つ。測定とテストで使う。
    pub fn wait(&self) {
        self.accurate.wait();
    }
}

fn guided_by_context(request: &SentenceRequest<'_>) -> bool {
    !request.left_context.is_empty() && request.reading.chars().count() <= GUIDED_READING
}

fn drops_alphabet(from: &[Sentence], to: &[Sentence]) -> bool {
    let letters = |sentences: &[Sentence]| {
        sentences.first().map_or(0, |best| {
            best.iter()
                .flat_map(|word| word.word.chars())
                .filter(char::is_ascii_alphabetic)
                .count()
        })
    };
    letters(to) < letters(from)
}

impl SentenceModel for Mitsume {
    fn convert(&self, request: &SentenceRequest<'_>) -> Vec<Sentence> {
        let accurate = self.accurate.get();
        let guided = guided_by_context(request);
        if guided && request.thorough {
            if let Some((best, _)) = accurate.as_ref().and_then(|model| run(model, request)) {
                if !best.is_empty() {
                    return best;
                }
            }
        }
        let Some((sentences, margin)) = run(&self.fast, request) else {
            return Vec::new();
        };
        let limit = if request.thorough {
            ESCALATION_MARGIN
        } else if guided {
            GUIDED_ESCALATION_MARGIN
        } else {
            KEYSTROKE_ESCALATION_MARGIN
        };
        if margin < limit {
            if let Some(accurate) = accurate {
                if let Some((better, certainty)) = run(&accurate, request) {
                    let decided = request.thorough
                        || margin < KEYSTROKE_ESCALATION_MARGIN
                        || certainty >= OVERTURNING_MARGIN
                        || !drops_alphabet(&sentences, &better);
                    if decided && !better.is_empty() {
                        return better;
                    }
                }
            }
        }
        sentences
    }
}

/// 読み込んだモデル。読めなかったものは `None`
type Opened = HashMap<PathBuf, Option<Arc<Mitsume>>>;

static OPENED: Mutex<Option<Opened>> = Mutex::new(None);

/// `directory` のモデル。プロセスの中で 1 つだけ読み込む。読めなければ `None`（`refresh` を呼ぶまで
/// 読み直さない）。
pub fn open(directory: &Path) -> Option<Arc<Mitsume>> {
    if !directory.is_dir() {
        return None;
    }
    lock(&OPENED)
        .get_or_insert_with(HashMap::new)
        .entry(directory.to_path_buf())
        .or_insert_with(|| load(directory))
        .clone()
}

fn load(directory: &Path) -> Option<Arc<Mitsume>> {
    match Mitsume::open(directory) {
        Ok(model) => Some(Arc::new(model)),
        Err(error) => {
            shared::log_error!("Failed to load the sentence model: {error}");
            neural_model::distrust(directory);
            None
        }
    }
}

/// `directory` のモデルか、その medium を読めなかった。
pub(crate) fn failed(directory: &Path) -> bool {
    lock(&OPENED)
        .as_ref()
        .and_then(|opened| opened.get(directory))
        .is_some_and(|model| model.as_ref().is_none_or(|model| model.accurate.failed()))
}

/// 読めなかったか、ファイルが変わっていれば読み直す。変換を待たせないよう、読み込みの間はロックを持たない。
pub(crate) fn refresh(directory: &Path) {
    let current = lock(&OPENED)
        .as_ref()
        .and_then(|opened| opened.get(directory).cloned().flatten());
    if current.is_some_and(|model| {
        !model.accurate.failed() && model.stamp == neural_model::stamp(directory)
    }) {
        return;
    }
    let model = load(directory);
    let old = lock(&OPENED)
        .get_or_insert_with(HashMap::new)
        .insert(directory.to_path_buf(), model);
    drop(old);
}

/// medium まで読み込むのを待ち、全部読めたかを返す。
pub(crate) fn wait(directory: &Path) -> bool {
    let model = lock(&OPENED)
        .as_ref()
        .and_then(|opened| opened.get(directory).cloned().flatten());
    model.is_some_and(|model| {
        model.wait();
        !model.accurate.failed()
    })
}

/// 変換エンジンに渡す形にする。
pub fn reference(model: &Arc<Mitsume>) -> SentenceModelRef {
    SentenceModelRef(Arc::clone(model) as Arc<dyn SentenceModel>)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "実モデル（KUZUKEY_MODEL）が要る"]
    fn a_replaced_model_is_loaded_again() {
        let source = PathBuf::from(std::env::var("KUZUKEY_MODEL").expect("KUZUKEY_MODEL"));
        let directory = source.with_extension(format!("refresh-{}", std::process::id()));
        for folder in ["nano", "medium"] {
            std::fs::create_dir_all(directory.join(folder)).unwrap();
        }
        let place = |name: &str| {
            std::fs::hard_link(source.join(name), directory.join(name)).unwrap();
        };
        for name in [
            "english.dat",
            "lexicon.dict",
            "vocab.json",
            "nano/config.json",
            "nano/model.safetensors",
            "medium/config.json",
        ] {
            place(name);
        }
        let broken = open(&directory).unwrap();
        assert!(!wait(&directory));
        assert!(failed(&directory));

        place("medium/model.safetensors");
        refresh(&directory);
        assert!(wait(&directory));
        let loaded = open(&directory).unwrap();
        assert!(!Arc::ptr_eq(&broken, &loaded));
        refresh(&directory);
        assert!(Arc::ptr_eq(&loaded, &open(&directory).unwrap()));

        lock(&OPENED).as_mut().unwrap().remove(&directory);
        drop((broken, loaded));
        std::fs::remove_dir_all(&directory).unwrap();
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

    fn text(mut sentence: Sentence) -> String {
        add_okurigana(&mut sentence, &[]);
        sentence.into_iter().map(|word| word.word).collect()
    }

    #[test]
    fn adds_the_okurigana_only_before_masu() {
        for (words, expected) in [
            (vec![("はじめ", "始"), ("ます", "ます")], "始めます"),
            (vec![("はじめ", "始"), ("ました", "ました")], "始めました"),
            (vec![("み", "見"), ("ます", "ます")], "見ます"),
            (vec![("はじめ", "始"), ("さん", "さん")], "始さん"),
            (vec![("はじめ", "始め"), ("ます", "ます")], "始めます"),
            (vec![("はじめ", "始"), ("ます", "増す")], "始増す"),
            (
                vec![("はじめ", "始"), ("まし", "まし"), ("た", "た")],
                "始めました",
            ),
            (vec![("いま", "今"), ("ますます", "ますます")], "今ますます"),
            (
                vec![("まえ", "前"), ("ます", "ます"), ("ます", "ます")],
                "前ますます",
            ),
            (
                vec![("まえ", "前"), ("まし", "まし"), ("に", "に")],
                "前ましに",
            ),
            (vec![("よる", "夜"), ("ます", "ます")], "夜ます"),
        ] {
            assert_eq!(text(sentence(&words)), expected);
        }
    }

    #[test]
    fn notices_when_the_alphabet_is_dropped() {
        let lan = [sentence(&[("らん", "LAN"), ("けーぶる", "ケーブル")])];
        let run = [sentence(&[("らん", "ラン"), ("けーぶる", "ケーブル")])];
        let hot = [sentence(&[("あつい", "熱い")])];
        let summer = [sentence(&[("あつい", "暑い")])];
        assert!(drops_alphabet(&lan, &run));
        assert!(!drops_alphabet(&run, &lan));
        assert!(!drops_alphabet(&summer, &hot));
    }

    #[test]
    fn spans_join_the_words_that_follow() {
        let spans = spans(&sentence(&[("きょう", "今日"), ("は", "は")]));
        assert_eq!(
            spans,
            [("きょう", "今日"), ("きょうは", "今日は"), ("は", "は")]
                .map(|(reading, text)| (reading.to_string(), text.to_string()))
        );
    }
}
