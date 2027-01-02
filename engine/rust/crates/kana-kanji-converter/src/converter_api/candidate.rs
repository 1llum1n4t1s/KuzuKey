use swift_utils::{characters, nfc};

use super::template_data::{DateTemplateLiteral, RandomTemplateLiteral, TemplateLiteralProtocol};
use crate::PValue;
use crate::conversion_algorithms::LatticeRange;
use crate::dictionary_management::affinity::LeftWords;
use crate::dictionary_management::dicdata_store::DicdataStore;
use crate::dictionary_management::entry::{CIDData, DicdataElement, MIDData};
use crate::input_management::ComposingCount;

#[derive(Clone, Debug)]
pub struct ClauseDataUnit {
    pub mid: i64,
    pub next_lcid: i64,
    pub text: String,
    pub ranges: Vec<LatticeRange>,
    pub data_end_index: isize,
}

impl Default for ClauseDataUnit {
    fn default() -> Self {
        Self::new()
    }
}

impl ClauseDataUnit {
    #[must_use]
    pub fn new() -> Self {
        Self {
            mid: MIDData::Eos.mid(),
            next_lcid: CIDData::Eos.cid(),
            text: String::new(),
            ranges: Vec::new(),
            data_end_index: -1,
        }
    }

    pub fn merge(&mut self, unit: &Self) {
        self.text.push_str(&unit.text);
        self.ranges.extend_from_slice(&unit.ranges);
        self.next_lcid = unit.next_lcid;
    }
}

impl PartialEq for ClauseDataUnit {
    fn eq(&self, other: &Self) -> bool {
        self.mid == other.mid
            && self.next_lcid == other.next_lcid
            && same_string(&self.text, &other.text)
            && self.ranges == other.ranges
    }
}

#[derive(Clone, Debug)]
pub struct CandidateData {
    pub clauses: Vec<(ClauseDataUnit, PValue)>,
    pub data: Vec<DicdataElement>,
    pub left_words: LeftWords,
}

impl CandidateData {
    #[must_use]
    pub fn new(clauses: Vec<(ClauseDataUnit, PValue)>, data: Vec<DicdataElement>) -> Self {
        Self {
            clauses,
            data,
            left_words: LeftWords::EMPTY,
        }
    }

    #[must_use]
    pub fn last_clause(&self) -> Option<&ClauseDataUnit> {
        self.clauses.last().map(|(clause, _)| clause)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.clauses.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompleteAction {
    MoveCursor(isize),
}

impl PartialEq for ComposingCount {
    fn eq(&self, other: &Self) -> bool {
        flatten(self) == flatten(other)
    }
}

impl Eq for ComposingCount {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FlatKind {
    Input,
    Surface,
}

type Flat = (FlatKind, isize);

fn flatten(count: &ComposingCount) -> Vec<Flat> {
    match count {
        ComposingCount::InputCount(value) => {
            if *value == 0 {
                Vec::new()
            } else {
                vec![(FlatKind::Input, *value)]
            }
        }
        ComposingCount::SurfaceCount(value) => {
            if *value == 0 {
                Vec::new()
            } else {
                vec![(FlatKind::Surface, *value)]
            }
        }
        ComposingCount::Composite(lhs, rhs) => {
            let l_flatten = flatten(lhs);
            let r_flatten = flatten(rhs);
            match (l_flatten.last(), r_flatten.first()) {
                (Some(&(FlatKind::Input, l)), Some(&(FlatKind::Input, r))) => {
                    merged(&l_flatten, &r_flatten, (FlatKind::Input, l + r))
                }
                (Some(&(FlatKind::Surface, l)), Some(&(FlatKind::Surface, r))) => {
                    merged(&l_flatten, &r_flatten, (FlatKind::Surface, l + r))
                }
                _ => l_flatten.into_iter().chain(r_flatten).collect(),
            }
        }
    }
}

fn merged(l_flatten: &[Flat], r_flatten: &[Flat], merged: Flat) -> Vec<Flat> {
    l_flatten
        .iter()
        .take(l_flatten.len().saturating_sub(1))
        .copied()
        .chain(std::iter::once(merged))
        .chain(r_flatten.iter().skip(1).copied())
        .collect()
}

fn same_string(a: &str, b: &str) -> bool {
    a == b || nfc(a) == nfc(b)
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub text: String,
    pub value: PValue,
    pub composing_count: ComposingCount,
    pub last_mid: i64,
    pub data: Vec<DicdataElement>,
    pub actions: Vec<CompleteAction>,
    pub inputable: bool,
    pub ruby_count: usize,
    pub is_learning_target: bool,
}

impl Candidate {
    #[must_use]
    pub fn new(
        text: impl Into<String>,
        value: PValue,
        composing_count: ComposingCount,
        last_mid: i64,
        data: Vec<DicdataElement>,
        inputable: bool,
        is_learning_target: bool,
    ) -> Self {
        let ruby_count = data
            .iter()
            .map(|element| characters(&element.ruby).len())
            .sum();
        Self {
            text: text.into(),
            value,
            composing_count,
            last_mid,
            data,
            actions: Vec::new(),
            inputable,
            ruby_count,
            is_learning_target,
        }
    }

    #[must_use]
    pub fn simple(
        text: impl Into<String>,
        value: PValue,
        composing_count: ComposingCount,
        last_mid: i64,
        data: Vec<DicdataElement>,
    ) -> Self {
        Self::new(text, value, composing_count, last_mid, data, true, true)
    }

    pub fn with_actions(&mut self, actions: Vec<CompleteAction>) {
        self.actions = actions;
    }
}

fn is_line_terminator(c: char) -> bool {
    matches!(
        c,
        '\u{000A}'..='\u{000D}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

fn starts_with_at(text: &[char], pos: usize, literal: &str) -> Option<usize> {
    let mut at = pos;
    for expected in literal.chars() {
        if text.get(at) != Some(&expected) {
            return None;
        }
        at += 1;
    }
    Some(at)
}

fn match_segments(text: &[char], segments: &[&str], idx: usize, pos: usize) -> Option<usize> {
    let Some(literal) = segments.get(idx) else {
        return Some(pos);
    };
    let mut gap_end = pos;
    loop {
        if let Some(after) = starts_with_at(text, gap_end, literal)
            && let Some(end) = match_segments(text, segments, idx + 1, after)
        {
            return Some(end);
        }
        let next = text.get(gap_end)?;
        if is_line_terminator(*next) {
            return None;
        }
        gap_end += 1;
    }
}

fn find_template(text: &[char], segments: &[&str]) -> Option<(usize, usize)> {
    let first = segments.first()?;
    for start in 0..text.len() {
        if let Some(after) = starts_with_at(text, start, first)
            && let Some(end) = match_segments(text, segments, 1, after)
        {
            return Some((start, end));
        }
    }
    None
}

const DATE_EXPRESSION: [&str; 6] = [
    "<date format=\"",
    "\" type=\"",
    "\" language=\"",
    "\" delta=\"",
    "\" deltaunit=\"",
    "\">",
];
const RANDOM_EXPRESSION: [&str; 3] = ["<random type=\"", "\" value=\"", "\">"];

fn replace_templates(
    text: &str,
    segments: &[&str],
    preview: impl Fn(&str) -> Option<String>,
) -> String {
    let mut new_text: Vec<char> = text.chars().collect();
    let mut from = 0;
    while let Some((start, end)) = find_template(new_text.get(from..).unwrap_or_default(), segments)
    {
        let (start, end) = (from + start, from + end);
        let template_string: String = new_text
            .get(start..end)
            .unwrap_or_default()
            .iter()
            .collect();
        match preview(&template_string) {
            Some(value) => {
                new_text.splice(start..end, value.chars());
            }
            None => from = start + 1,
        }
    }
    new_text.into_iter().collect()
}

impl Candidate {
    #[must_use]
    pub fn parse_template_text(text: &str) -> String {
        if !text.contains('<') {
            return text.to_owned();
        }
        let new_text = replace_templates(text, &DATE_EXPRESSION, |template| {
            DateTemplateLiteral::import(template).map(|literal| literal.preview_string())
        });
        replace_templates(&new_text, &RANDOM_EXPRESSION, |template| {
            RandomTemplateLiteral::import(template).map(|literal| literal.preview_string())
        })
    }

    pub fn parse_template(&mut self) {
        let new_text = Self::parse_template_text(&self.text);
        if !same_string(&self.text, &new_text) {
            self.text = new_text;
            self.is_learning_target = false;
        }
    }

    #[must_use]
    pub fn make_prefix_clause_candidate(data: &[DicdataElement]) -> Self {
        let mut text = String::new();
        let mut composing_count: isize = 0;
        let mut last_rcid = CIDData::Bos.cid();
        let mut last_mid: i64 = 501;
        let mut candidate_data: Vec<DicdataElement> = Vec::new();
        for item in data {
            if DicdataStore::is_clause(last_rcid, item.lcid) {
                break;
            }
            text.push_str(&item.word);
            composing_count += isize::try_from(characters(&item.ruby).len()).unwrap_or(isize::MAX);
            last_rcid = item.rcid;
            if item.mid != 500 && DicdataStore::include_mm_value_calculation(item) {
                last_mid = item.mid;
            }
            candidate_data.push(item.clone());
        }
        Self::simple(
            text,
            -5.0,
            ComposingCount::SurfaceCount(composing_count),
            last_mid,
            candidate_data,
        )
    }
}

impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        same_string(&self.text, &other.text)
            && self.value == other.value
            && self.composing_count == other.composing_count
            && self.last_mid == other.last_mid
            && self.data == other.data
            && self.actions == other.actions
            && self.inputable == other.inputable
            && self.ruby_count == other.ruby_count
            && self.is_learning_target == other.is_learning_target
    }
}
