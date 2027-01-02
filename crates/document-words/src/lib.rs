mod convert;
pub mod docx;
mod ooxml;
pub mod pdf;
pub mod pptx;
mod segment;
pub mod xlsx;

use std::collections::HashMap;
use std::error::Error;
use std::path::Path;

use convert::Converter;
use segment::{Kind, Segmenter, Token};

const MAX_READING: usize = 30;
const MIN_READING: usize = 3;
const MAX_DIFFERENCE: f64 = 0.4;

const MAX_TOKENS: usize = 30;

const MAX_LATIN_WORDS: usize = 4;
const MAX_WORD: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundWord {
    pub word: String,
    pub reading: String,
    pub count: usize,
    pub uncertain: bool,
}

pub struct Finder {
    segmenter: Segmenter,
    converter: Converter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Guess,
    Doubtful,
    Sure,
    Written,
}

impl Finder {
    pub fn load(dictionary: &Path) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            segmenter: Segmenter::load(dictionary)?,
            converter: Converter::new(dictionary),
        })
    }

    pub fn find(
        &mut self,
        text: &str,
        limit: usize,
        wanted: impl Fn(&str) -> bool,
    ) -> Vec<FoundWord> {
        let mut found = Vec::<Term>::new();
        let mut places = HashMap::<String, usize>::new();
        for line in text.split(['\r', '\n', '。', '！', '？', '\t']) {
            let line = normalize(line);
            let tokens = self.segmenter.segment(&line);
            let written = written_readings(&tokens)
                .into_iter()
                .map(|(word, reading, source)| (word, 0, Some((reading, source))));
            let terms = tokens.chunk_by(continues).filter_map(trim).map(|term| {
                let word = term.iter().map(|token| token.text).collect();
                (word, 1, guess(term))
            });
            for (word, count, reading) in terms.chain(written) {
                let place = *places.entry(word).or_insert_with_key(|word| {
                    found.push(Term {
                        word: word.clone(),
                        ..Term::default()
                    });
                    found.len() - 1
                });
                let term = &mut found[place];
                term.count += count;
                let source = |reading: &Option<(String, Source)>| reading.as_ref().map(|r| r.1);
                if source(&reading) > source(&term.reading) {
                    term.reading = reading;
                }
            }
        }
        for line in text.lines().map(normalize) {
            for part in line.split(|c: char| !c.is_ascii_alphanumeric() && c != ' ') {
                let words: Vec<&str> = part.split(' ').collect();
                for length in 2..=MAX_LATIN_WORDS {
                    for run in words.windows(length) {
                        if let Some(&place) = places.get(&run.join(" ")) {
                            found[place].count += 1;
                        }
                    }
                }
            }
        }
        found.sort_by_key(|term| std::cmp::Reverse(term.count));
        found
            .into_iter()
            .filter_map(|term| {
                let (reading, source) = term.reading?;
                ((MIN_READING..=MAX_READING).contains(&reading.chars().count())
                    && term.word.chars().count() <= MAX_WORD
                    && to_hiragana(&reading)
                        .chars()
                        .all(|c| matches!(c, 'ぁ'..='ゖ' | 'ー' | '・'))
                    && !term.word.chars().all(|c| matches!(c, 'ぁ'..='ゖ' | 'ー'))
                    && wanted(&term.word)
                    && !self.segmenter.knows(&term.word, &reading)
                    && !self.converter.gives(&reading, &term.word))
                .then(|| FoundWord {
                    word: term.word,
                    reading: to_hiragana(&reading),
                    count: term.count.max(1),
                    uncertain: source < Source::Sure,
                })
            })
            .take(limit)
            .collect()
    }
}

#[derive(Default)]
struct Term {
    word: String,
    count: usize,
    reading: Option<(String, Source)>,
}

fn normalize(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '０'..='９' | 'Ａ'..='Ｚ' | 'ａ'..='ｚ' => {
                char::from_u32(c as u32 - 0xFEE0).unwrap_or(c)
            }
            '\u{3000}' => ' ',
            _ => c,
        })
        .collect()
}

fn to_hiragana(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn to_katakana(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'ぁ'..='ゖ' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn continues(left: &Token, right: &Token) -> bool {
    let mut chars = right.text.chars();
    let phrase = chars.next().is_some_and(|c| ('ぁ'..='ゖ').contains(&c))
        && !chars.all(|c| ('ぁ'..='ゖ').contains(&c) || c == 'ー');
    left.kind.is_noun() && right.kind.is_noun() && !phrase
}

fn trim<'a, 'b>(run: &'b [Token<'a>]) -> Option<&'b [Token<'a>]> {
    let start = run.iter().position(|t| t.kind != Kind::Suffix)?;
    let end = run.iter().rposition(|t| t.kind != Kind::Prefix)? + 1;
    let term = run.get(start..end)?;
    (term
        .iter()
        .any(|t| t.kind == Kind::Noun || t.kind == Kind::Unknown)
        && (term.len() > 1 || term.iter().any(|t| t.kind == Kind::Unknown)))
    .then_some(term)
}

fn guess(term: &[Token]) -> Option<(String, Source)> {
    let mut reading = String::new();
    let mut sure = true;
    for token in term {
        reading += token.reading.as_deref()?;
        sure &= token.sure;
    }
    Some((reading, if sure { Source::Sure } else { Source::Guess }))
}

fn written_readings(tokens: &[Token]) -> Vec<(String, String, Source)> {
    let mut found = Vec::new();
    for (open, _) in tokens
        .iter()
        .enumerate()
        .filter(|(_, t)| matches!(t.text, "(" | "（" | "《" | "【" | "["))
    {
        let inside: String = tokens[open + 1..]
            .iter()
            .map(|t| t.text)
            .take(MAX_TOKENS)
            .take_while(|text| !matches!(*text, ")" | "）" | "》" | "】" | "]"))
            .collect();
        let is_kana = |c: char| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヶ' | 'ー');
        if !(2..=MAX_READING).contains(&inside.chars().count()) || !inside.chars().all(is_kana) {
            continue;
        }
        let reading = to_katakana(&inside);
        let is_word = |t: &Token| t.text.bytes().all(|b| b.is_ascii_alphanumeric());
        let latin = open > 0 && is_word(&tokens[open - 1]);
        let mut start = tokens[..open]
            .iter()
            .rposition(|t| {
                if latin {
                    !is_word(t) && t.text != " "
                } else {
                    !t.kind.is_noun()
                }
            })
            .map_or(0, |at| at + 1)
            .max(open.saturating_sub(MAX_TOKENS));
        while start < open && tokens[start].text == " " {
            start += 1;
        }
        let run = &tokens[start..open];
        let latin_words = run.iter().filter(|t| t.text != " ").count();
        if latin && latin_words > MAX_LATIN_WORDS {
            continue;
        }
        let best = (0..run.len())
            .map(|from| {
                let guessed: String = run[from..]
                    .iter()
                    .filter_map(|t| t.reading.as_deref())
                    .collect();
                (from, difference(&guessed, &reading))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((from, distance)) = best else {
            continue;
        };
        let (from, source) = if latin {
            let sure = latin_words <= 2;
            (
                0,
                if sure {
                    Source::Written
                } else {
                    Source::Doubtful
                },
            )
        } else if distance <= MAX_DIFFERENCE {
            (from, Source::Written)
        } else if run.len() > 1
            && run.iter().any(|t| !t.sure)
            && !inside.contains(|c| ('ァ'..='ヶ').contains(&c))
        {
            (0, Source::Doubtful)
        } else {
            continue;
        };
        let word: String = run[from..].iter().map(|t| t.text).collect();
        if !word.chars().all(is_kana) {
            found.push((word, reading, source));
        }
    }
    found
}

fn difference(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (diagonal + usize::from(x != y))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            diagonal = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()] as f64 / a.len().max(b.len()).max(1) as f64
}
