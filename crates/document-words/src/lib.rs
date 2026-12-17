//! 文章から、今の変換では出ない言葉を拾って読みを付ける。
//!
//! 辞書の単語と接続で文章を区切り、続いた名詞を 1 つの言葉にまとめる。読みは、文章に書いてある読み
//! （「葛餅（くずもち）」）か、区切った単語の読みをつないだもの。その読みを実際に変換して、先頭に
//! その表記が出る言葉は、登録しなくてよいので除く。特定の言葉を名指しした表は持たない。
//!
//! ここはファイルにもダイアログにも触れない（辞書は読む）。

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

/// 読みの長さの上限。ユーザー辞書に登録できる長さより短く、言葉とは呼べない長い並びを除く
const MAX_READING: usize = 30;
const MIN_READING: usize = 3;
/// 括弧の中のかなを読みとみなす、区切りから求めた読みとの違いの上限（長さに対する割合）
const MAX_DIFFERENCE: f64 = 0.4;

/// 読みが書いてあるかを調べる、括弧の前と中の単語の数。閉じない括弧や区切りの無い文章で、遅くしない
const MAX_TOKENS: usize = 30;

/// 読みの書いてある英語の言葉の、単語の数の上限。超えたら言葉ではなく文とみなす
const MAX_LATIN_WORDS: usize = 4;
/// 語句の長さの上限。ユーザー辞書に登録できる長さと同じ
const MAX_WORD: usize = 100;

/// 拾った言葉
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundWord {
    pub word: String,
    /// ひらがな
    pub reading: String,
    /// 文章に出てきた回数
    pub count: usize,
    /// 読みを推定していて、違う読みもありえる
    pub uncertain: bool,
}

pub struct Finder {
    segmenter: Segmenter,
    converter: Converter,
}

/// 読みの出どころ。後ろほど確か
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Guess,
    /// 書いてあるが、読みではなく説明かもしれない
    Doubtful,
    Sure,
    Written,
}

impl Finder {
    /// 配布する変換辞書（`Dictionary`）を読む
    pub fn load(dictionary: &Path) -> Result<Self, Box<dyn Error>> {
        Ok(Self {
            segmenter: Segmenter::load(dictionary)?,
            converter: Converter::new(dictionary),
        })
    }

    /// 言葉を、出てきた回数の多い順に `limit` 個まで返す。同じ回数なら、先に出てきた順。
    /// `wanted` が偽を返す言葉は除く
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
        // 空白を含む英語の言葉は、区切ると別々の単語になるので、ここで数える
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
        // 変換は 1 語に数 ms かかるので、`limit` 個が見つかるまでにする
        found
            .into_iter()
            .filter_map(|term| {
                let (reading, source) = term.reading?;
                ((MIN_READING..=MAX_READING).contains(&reading.chars().count())
                    && term.word.chars().count() <= MAX_WORD
                    // 「ヺ」など、ひらがなの無い字の読みは登録できない
                    && to_hiragana(&reading).chars().all(|c| matches!(c, 'ぁ'..='ゖ' | 'ー' | '・'))
                    // ひらがなだけの言葉は、変換しなくても打てる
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

/// 文章に出てきた言葉
#[derive(Default)]
struct Term {
    word: String,
    count: usize,
    /// 片仮名の読み
    reading: Option<(String, Source)>,
}

/// 全角の英数字と空白を半角にする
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

/// 2 つの単語が、1 つの言葉として続くか。辞書には「を提供」のように助詞から始まる名詞もあるので、
/// 仮名で始まって漢字か片仮名が続く単語の前では切る
fn continues(left: &Token, right: &Token) -> bool {
    let mut chars = right.text.chars();
    let phrase = chars.next().is_some_and(|c| ('ぁ'..='ゖ').contains(&c))
        && !chars.all(|c| ('ぁ'..='ゖ').contains(&c) || c == 'ー');
    left.kind.is_noun() && right.kind.is_noun() && !phrase
}

/// 言葉の先頭にならない接尾と、末尾にならない接頭を外す。名詞が残らなければ `None`
fn trim<'a, 'b>(run: &'b [Token<'a>]) -> Option<&'b [Token<'a>]> {
    let start = run.iter().position(|t| t.kind != Kind::Suffix)?;
    let end = run.iter().rposition(|t| t.kind != Kind::Prefix)? + 1;
    let term = run.get(start..end)?;
    // 1 語だけの言葉は、辞書に無い語だけを拾う
    (term
        .iter()
        .any(|t| t.kind == Kind::Noun || t.kind == Kind::Unknown)
        && (term.len() > 1 || term.iter().any(|t| t.kind == Kind::Unknown)))
    .then_some(term)
}

/// 区切った単語の読みをつなぐ。読みの分からない字があれば `None`
fn guess(term: &[Token]) -> Option<(String, Source)> {
    let mut reading = String::new();
    let mut sure = true;
    for token in term {
        reading += token.reading.as_deref()?;
        sure &= token.sure;
    }
    Some((reading, if sure { Source::Sure } else { Source::Guess }))
}

/// 「葛餅（くずもち）」のように、すぐ後ろの括弧に読みが書いてある言葉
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
        // 英語の言葉は、空白を含めて 1 つとみなす（「Job Controller（ジョブコントローラー）」）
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
        // 区切りから求めた読みが、書いてある読みにいちばん近い所から始まるとみなす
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
            // 3 語からは、文の一部かもしれない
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
            // 読みにくい名前。片仮名のときは言い換え（「顧客（ターゲット）」）が多いので使わない。
            // 辞書にある 1 語の後ろは、読みではなく説明（「人気（とても）」）
            (0, Source::Doubtful)
        } else {
            continue;
        };
        let word: String = run[from..].iter().map(|t| t.text).collect();
        // かなだけの言葉の括弧は、読みではなく言い換え
        if !word.chars().all(is_kana) {
            found.push((word, reading, source));
        }
    }
    found
}

/// 1 文字の足し引きと置き換えの回数を、長いほうの長さで割った値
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
