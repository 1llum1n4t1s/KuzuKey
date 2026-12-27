//! 文節変換の状態と、文節への区切り方。

use kana_kanji_converter::converter_api::Candidate;
use kana_kanji_converter::dictionary_management::dicdata_store::DicdataStore;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};
use kana_kanji_converter::input_management::composing_text::ComposingCount;
use shared::proto;
use swift_utils::string_utils::StringUtils;
use swift_utils::{character_count, Character};

use crate::corrections::Kind;
use crate::digits::{self, Widths};

/// 候補が、学習で覚えた語を含むか。
pub(crate) fn learned(candidate: &Candidate) -> bool {
    candidate.data.iter().any(|element| {
        element
            .metadata
            .contains(DicdataElementMetadata::IS_LEARNED)
    })
}

/// 文節の候補。学習しないもの（ひらがな・カタカナ）は `candidate` が None。
pub(crate) struct Choice {
    pub text: String,
    pub candidate: Option<Candidate>,
    /// F6〜F10 などで指定した文字列。数字の幅を、打ったときの幅に直さない
    pub literal: bool,
    /// 校正支援が足した候補の説明（`proofread::Kind::label`）。それ以外は空
    pub note: &'static str,
}

pub(crate) struct Unit {
    pub reading: String,
    /// 0 番目は区切ったときの文字列。伸び縮みして作り直した文節は、候補を並べるまで空
    pub choices: Vec<Choice>,
    pub selected: usize,
    /// 変換した候補まで並べたか（注目したときに 1 回だけ並べる）
    pub listed: bool,
    /// 利用者が決定した文節（注目も区切り直しもしない）
    pub decided: bool,
}

impl Choice {
    /// 画面に出す文字列。
    fn shown(&self, widths: &Widths, skip: usize) -> String {
        match &self.candidate {
            _ if self.literal => self.text.clone(),
            Some(candidate) => widths.apply_candidate(&self.text, &candidate.data, skip),
            None => widths.apply(&self.text, skip),
        }
    }
}

impl Unit {
    pub fn new(reading: String, first: Option<Choice>) -> Self {
        Self {
            reading,
            choices: first.into_iter().collect(),
            selected: 0,
            listed: false,
            decided: false,
        }
    }

    /// 同じ文字列の候補が無ければ足す。
    pub fn push(&mut self, choice: Choice) {
        if self
            .choices
            .iter()
            .all(|other| other.text != choice.text || other.literal != choice.literal)
        {
            self.choices.push(choice);
        }
    }

    /// 校正支援の候補を、0 番目（区切ったときの文字列）のすぐ後ろに置く。同じ文字列の候補が
    /// あれば、それを動かして印を付ける。選んでいる候補は変えない。
    pub fn insert_note(&mut self, mut choice: Choice) {
        if self.choices.is_empty() {
            return;
        }
        let chosen = self.selected;
        let existing = self
            .choices
            .iter()
            .position(|other| other.text == choice.text && !other.literal);
        // 0 番目と同じ文字列なら、直すところが無い
        if existing == Some(0) {
            return;
        }
        if let Some(at) = existing {
            let note = choice.note;
            choice = self.choices.remove(at);
            choice.note = note;
            if chosen == at {
                self.selected = 1;
            } else if (1..at).contains(&chosen) {
                self.selected = chosen + 1;
            }
        } else if chosen >= 1 {
            self.selected = chosen + 1;
        }
        self.choices.insert(1, choice);
    }

    pub fn chosen(&self) -> Option<&Choice> {
        self.choices.get(self.selected)
    }

    /// 選んでいるのが変換の候補か。かなのまま・F6〜F10 などの文字列なら false。
    pub fn is_candidate(&self) -> bool {
        self.chosen()
            .is_some_and(|choice| choice.candidate.is_some())
    }

    /// 選んだ候補の単語。かなのままの候補など、単語が分からなければ空。
    pub fn words(&self) -> Vec<DicdataElement> {
        self.chosen()
            .and_then(|choice| choice.candidate.as_ref())
            .map_or_else(Vec::new, |candidate| candidate.data.clone())
    }

    /// 全角で打った数字があるときは、候補を見える文字列にそろえる。同じ表記は 1 つにまとめ、
    /// 数字だけの候補には反対の幅も並べる。`skip` は、この文節より前にある数字の数。
    pub fn settle_widths(&mut self, widths: &Widths, skip: usize) {
        if !widths.any_wide() {
            return;
        }
        let selected = std::mem::take(&mut self.selected);
        for (index, mut choice) in std::mem::take(&mut self.choices).into_iter().enumerate() {
            choice.text = choice.shown(widths, skip);
            choice.literal = true;
            let position = self
                .choices
                .iter()
                .position(|other| other.text == choice.text)
                .unwrap_or_else(|| {
                    self.choices.push(choice);
                    self.choices.len() - 1
                });
            if index == selected {
                self.selected = position;
            }
        }
        let others: Vec<Choice> = self
            .choices
            .iter()
            .filter_map(|choice| {
                Some(Choice {
                    text: digits::other_width(&choice.text)?,
                    candidate: choice.candidate.clone(),
                    literal: true,
                    note: "",
                })
            })
            .collect();
        for other in others {
            self.push(other);
        }
    }
}

pub(crate) struct ClauseConversion {
    pub units: Vec<Unit>,
    pub focus: usize,
    /// 確定したものと比べる、始めたときの表示。訂正を記録も学習もしないときは None
    pub origin: Option<Origin>,
}

/// 文節変換を始めたときの表示と、そこから先に確定した文節。
pub(crate) struct Origin {
    pub kind: Kind,
    /// 始めたときの変換。再変換の元の文字列なら None
    pub candidate: Option<Candidate>,
    pub reading: String,
    pub text: String,
    pub committed_reading: String,
    pub committed_text: String,
    /// 先に確定した文節に、日付の候補がある（変換の訂正とみなさない）
    pub dated: bool,
    /// 始めたときの、入力の左と右の文章
    pub before: String,
    pub after: String,
}

impl ClauseConversion {
    /// 各文節の選んでいる候補の単語をつないだもの。
    pub fn words(&self) -> Vec<DicdataElement> {
        self.units.iter().flat_map(Unit::words).collect()
    }

    /// 各文節の選んでいる文字列をつないだもの（表示と同じ数字の幅）。
    pub fn text(&self, widths: &Widths) -> String {
        self.response(widths)
            .clauses
            .into_iter()
            .map(|clause| clause.text)
            .collect()
    }

    pub fn response(&self, widths: &Widths) -> proto::EditClausesResponse {
        let focused = self.units.get(self.focus);
        // 各文節の読みより前にある数字の数
        let skips: Vec<usize> = self
            .units
            .iter()
            .scan(0, |total, unit| {
                let skip = *total;
                *total += digits::count(&unit.reading);
                Some(skip)
            })
            .collect();
        let focused_skip = skips.get(self.focus).copied().unwrap_or_default();
        proto::EditClausesResponse {
            clauses: self
                .units
                .iter()
                .zip(&skips)
                .map(|(unit, &skip)| proto::Clause {
                    reading: widths.apply(&unit.reading, skip),
                    text: unit
                        .chosen()
                        .map(|choice| choice.shown(widths, skip))
                        .unwrap_or_default(),
                    // 打った文字は Engine が埋める
                    input: String::new(),
                    decided: unit.decided,
                })
                .collect(),
            focus: i32::try_from(self.focus).unwrap_or(i32::MAX),
            candidates: focused
                .into_iter()
                .flat_map(|unit| &unit.choices)
                .map(|choice| choice.shown(widths, focused_skip))
                .collect(),
            selection: focused
                .map(|unit| i32::try_from(unit.selected).unwrap_or(i32::MAX))
                .unwrap_or_default(),
            composing_text: None,
            learned: focused
                .into_iter()
                .flat_map(|unit| &unit.choices)
                .map(|choice| choice.candidate.as_ref().is_some_and(learned))
                .collect(),
            notes: focused
                .into_iter()
                .flat_map(|unit| &unit.choices)
                .map(|choice| choice.note.to_string())
                .collect(),
            // DECIDE のときだけ Engine が埋める
            committed: 0,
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
        let length = character_count(&element.ruby);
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
            literal: false,
            note: "",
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
            literal: false,
            note: "",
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
                literal: false,
                note: "",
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
    use swift_utils::characters;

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

    fn unit(texts: &[&str], selected: usize) -> Unit {
        let mut unit = Unit::new(String::new(), None);
        unit.choices = texts.iter().map(|text| choice(text, "")).collect();
        unit.selected = selected;
        unit
    }

    fn choice(text: &str, note: &'static str) -> Choice {
        Choice {
            text: text.to_string(),
            candidate: None,
            literal: false,
            note,
        }
    }

    fn noted(unit: &Unit) -> Vec<(&str, &str)> {
        unit.choices
            .iter()
            .map(|choice| (choice.text.as_str(), choice.note))
            .collect()
    }

    #[test]
    fn inserts_a_noted_choice_second_and_keeps_the_selection() {
        // 新しい候補は 2 番目に入り、選んでいる候補は同じものを指し続ける
        for (selected, expected) in [(0, 0), (1, 2), (2, 3)] {
            let mut unit = unit(&["見れる", "みれる", "ミレル"], selected);
            unit.insert_note(choice("見られる", "ら抜き"));
            assert_eq!(
                noted(&unit),
                [
                    ("見れる", ""),
                    ("見られる", "ら抜き"),
                    ("みれる", ""),
                    ("ミレル", "")
                ]
            );
            assert_eq!(unit.selected, expected);
        }
        // すでにある候補は、動かして印を付ける
        for (selected, expected) in [(0, 0), (1, 2), (2, 1), (3, 3)] {
            let mut unit = unit(&["見れる", "みれる", "見られる", "ミレル"], selected);
            unit.insert_note(choice("見られる", "ら抜き"));
            assert_eq!(
                noted(&unit),
                [
                    ("見れる", ""),
                    ("見られる", "ら抜き"),
                    ("みれる", ""),
                    ("ミレル", "")
                ]
            );
            assert_eq!(unit.selected, expected);
        }
        // 0 番目と同じ文字列・候補の無い文節では、何もしない
        let mut same = unit(&["見られる"], 0);
        same.insert_note(choice("見られる", "ら抜き"));
        assert_eq!(noted(&same), [("見られる", "")]);
        let mut empty = unit(&[], 0);
        empty.insert_note(choice("見られる", "ら抜き"));
        assert!(empty.choices.is_empty());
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
