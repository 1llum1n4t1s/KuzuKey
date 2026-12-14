//! 文節変換の状態と、文節への区切り方。

use kana_kanji_converter::converter_api::Candidate;
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::entry::DicdataElement;
use kana_kanji_converter::input_management::composing_text::ComposingCount;
use shared::proto;
use swift_utils::string_utils::StringUtils;
use swift_utils::{characters, Character};

/// 文節の候補。学習しないもの（ひらがな・カタカナ）は `candidate` が None。
pub(crate) struct Choice {
    pub text: String,
    pub candidate: Option<Candidate>,
}

pub(crate) struct Unit {
    pub reading: String,
    /// 0 番目は区切ったときの文字列。伸び縮みして作り直した文節は、候補を並べるまで空
    pub choices: Vec<Choice>,
    pub selected: usize,
    /// 変換した候補まで並べたか（注目したときに 1 回だけ並べる）
    pub listed: bool,
}

impl Unit {
    pub fn new(reading: String, first: Option<Choice>) -> Self {
        Self {
            reading,
            choices: first.into_iter().collect(),
            selected: 0,
            listed: false,
        }
    }

    /// 同じ文字列の候補が無ければ足す。
    pub fn push(&mut self, choice: Choice) {
        if self.choices.iter().all(|other| other.text != choice.text) {
            self.choices.push(choice);
        }
    }

    pub fn chosen(&self) -> Option<&Choice> {
        self.choices.get(self.selected)
    }
}

pub(crate) struct ClauseConversion {
    pub units: Vec<Unit>,
    pub focus: usize,
}

impl ClauseConversion {
    /// 各文節の選んでいる文字列をつないだもの。
    pub fn text(&self) -> String {
        joined(&self.units)
    }

    pub fn response(&self) -> proto::EditClausesResponse {
        let focused = self.units.get(self.focus);
        proto::EditClausesResponse {
            clauses: self
                .units
                .iter()
                .map(|unit| proto::Clause {
                    reading: unit.reading.clone(),
                    text: unit
                        .chosen()
                        .map(|choice| choice.text.clone())
                        .unwrap_or_default(),
                    // 打った文字は Engine が埋める
                    input: String::new(),
                })
                .collect(),
            focus: i32::try_from(self.focus).unwrap_or(i32::MAX),
            candidates: focused
                .into_iter()
                .flat_map(|unit| &unit.choices)
                .map(|choice| choice.text.clone())
                .collect(),
            selection: focused
                .map(|unit| i32::try_from(unit.selected).unwrap_or(i32::MAX))
                .unwrap_or_default(),
            composing_text: None,
        }
    }
}

/// 候補の読み（カタカナ）が `reading` の全体と一致するか。
pub(crate) fn reads_as(candidate: &Candidate, reading: &str) -> bool {
    let ruby: String = candidate
        .data
        .iter()
        .map(|element| element.ruby.as_str())
        .collect();
    ruby == reading.to_katakana()
}

/// 各文節の選んでいる文字列をつないだもの。
pub(crate) fn joined(units: &[Unit]) -> String {
    units
        .iter()
        .filter_map(Unit::chosen)
        .map(|choice| choice.text.as_str())
        .collect()
}

/// 語の列を、エンジンと同じ区切りで文節に分ける。返すのは (読みの文字数, 文字列, 語)。
/// 文字列が空の語は、前の文節につなぐ。
pub fn split_clauses(data: &[DicdataElement]) -> Vec<(usize, String, Vec<DicdataElement>)> {
    let mut clauses: Vec<(usize, String, Vec<DicdataElement>)> = Vec::new();
    let mut last_rcid = None;
    for element in data {
        let length = characters(&element.ruby).len();
        let starts_clause = !element.word.is_empty()
            && last_rcid.is_some_and(|rcid| DicdataStore::is_clause(rcid, element.lcid));
        match clauses.last_mut() {
            Some((total, word, elements)) if !starts_clause => {
                *total += length;
                word.push_str(&element.word);
                elements.push(element.clone());
            }
            _ => clauses.push((length, element.word.clone(), vec![element.clone()])),
        }
        last_rcid = Some(element.rcid);
    }
    clauses
}

/// `reading` 全体を、その読みの候補 `candidate` の区切りで文節に分ける。
/// 候補が無ければ、かなのままの 1 文節にする。読みが空なら文節は無い。
pub(crate) fn divide(reading: &[Character], candidate: Option<&Candidate>) -> Vec<Unit> {
    if reading.is_empty() {
        return Vec::new();
    }
    let kana = |part: &[Character]| -> Unit {
        let text: String = part.iter().map(Character::as_str).collect();
        let choice = Choice {
            text: text.clone(),
            candidate: None,
        };
        Unit::new(text, Some(choice))
    };
    let Some(candidate) = candidate else {
        return vec![kana(reading)];
    };

    let pieces = split_clauses(&candidate.data);
    if pieces.iter().map(|(length, _, _)| length).sum::<usize>() > reading.len() {
        let mut unit = kana(reading);
        unit.choices = vec![Choice {
            text: candidate.text.clone(),
            candidate: Some(candidate.clone()),
        }];
        return vec![unit];
    }

    let mut rest = reading;
    let mut units = Vec::new();
    for (length, word, data) in pieces {
        let Some((part, after)) = rest.split_at_checked(length) else {
            break;
        };
        rest = after;
        // テンプレートの語は、表示する文字列に展開する
        let text = Candidate::parse_template_text(&word);
        let last_mid = data.last().map_or(501, |element| element.mid);
        let learned = Candidate::new(
            text.clone(),
            0.0,
            ComposingCount::SurfaceCount(isize::try_from(length).unwrap_or(isize::MAX)),
            last_mid,
            data,
            true,
            candidate.is_learning_target,
        );
        units.push(Unit::new(
            part.iter().map(Character::as_str).collect(),
            Some(Choice {
                text,
                candidate: Some(learned),
            }),
        ));
    }
    if !rest.is_empty() {
        units.push(kana(rest));
    }
    units
}

#[cfg(test)]
mod tests {
    use kana_kanji_converter::dictionary_management::entry::{CIDData, DicdataElementMetadata};

    use super::*;

    fn element(word: &str, ruby: &str, cid: i64) -> DicdataElement {
        DicdataElement::new(
            word,
            ruby,
            cid,
            cid,
            0,
            0.0,
            0.0,
            DicdataElementMetadata::EMPTY,
        )
    }

    fn noun(word: &str, ruby: &str) -> DicdataElement {
        element(word, ruby, CIDData::固有名詞.cid())
    }

    /// 係助詞の「は」（前の文節につながる）
    fn particle(word: &str, ruby: &str) -> DicdataElement {
        element(word, ruby, 261)
    }

    fn summary(data: &[DicdataElement]) -> Vec<(usize, String, usize)> {
        split_clauses(data)
            .into_iter()
            .map(|(length, word, elements)| (length, word, elements.len()))
            .collect()
    }

    fn candidate(data: Vec<DicdataElement>) -> Candidate {
        let text: String = data.iter().map(|element| element.word.as_str()).collect();
        Candidate::simple(text, 0.0, ComposingCount::InputCount(0), 0, data)
    }

    fn texts(reading: &str, candidate: Option<&Candidate>) -> Vec<(String, String)> {
        divide(&characters(reading), candidate)
            .iter()
            .map(|unit| {
                (
                    unit.reading.clone(),
                    unit.chosen()
                        .map(|choice| choice.text.clone())
                        .unwrap_or_default(),
                )
            })
            .collect()
    }

    fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
            .collect()
    }

    #[test]
    fn splits_before_each_content_word() {
        let data = [
            noun("今日", "キョウ"),
            particle("は", "ハ"),
            noun("天気", "テンキ"),
        ];
        assert_eq!(
            summary(&data),
            [(4, "今日は".to_string(), 2), (3, "天気".to_string(), 1)]
        );
        assert!(split_clauses(&[]).is_empty());
    }

    #[test]
    fn keeps_an_empty_word_in_the_previous_clause() {
        let data = [
            noun("今日", "キョウ"),
            noun("", "ハ"),
            noun("天気", "テンキ"),
        ];
        assert_eq!(
            summary(&data),
            [(4, "今日".to_string(), 2), (3, "天気".to_string(), 1)]
        );
    }

    #[test]
    fn counts_grapheme_clusters() {
        // 「か」＋結合濁点は 1 文字
        assert_eq!(
            summary(&[noun("蛾", "か\u{3099}")]),
            [(1, "蛾".to_string(), 1)]
        );
    }

    #[test]
    fn divides_the_reading_at_the_clause_boundaries() {
        let candidate = candidate(vec![
            noun("今日", "キョウ"),
            particle("は", "ハ"),
            noun("天気", "テンキ"),
        ]);
        assert_eq!(
            texts("きょうはてんき", Some(&candidate)),
            pairs(&[("きょうは", "今日は"), ("てんき", "天気")])
        );
        // 読みが長い分は、かなのまま足す
        assert_eq!(
            texts("きょうはてんきn", Some(&candidate)),
            pairs(&[("きょうは", "今日は"), ("てんき", "天気"), ("n", "n")])
        );
        // 区切りが読みを超えるときは 1 文節
        assert_eq!(
            texts("きょうは", Some(&candidate)),
            pairs(&[("きょうは", "今日は天気")])
        );
        assert_eq!(texts("きょう", None), pairs(&[("きょう", "きょう")]));
        assert!(texts("", Some(&candidate)).is_empty());
    }
}
