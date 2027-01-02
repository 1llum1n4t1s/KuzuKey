const BEFORE: usize = 4;
const AFTER: usize = 1;

const ABBREVIATIONS: [&str; 16] = [
    "pc", "tv", "db", "cd", "hp", "gb", "mb", "kb", "tb", "kg", "km", "cm", "mg", "ml", "hz", "vr",
];

pub fn body(reading: &str) -> &str {
    reading.trim_end_matches(|c: char| c.is_ascii_alphabetic())
}

pub fn is_suspicious(keys: &str, reading: &str) -> bool {
    if keys.chars().any(|c| c.is_ascii_uppercase()) {
        return false;
    }
    if reading.len().saturating_sub(body(reading).len()) > 2 {
        return false;
    }
    (1..=2).contains(&stuck_letters(reading)) && !has_abbreviation(reading)
}

fn has_abbreviation(reading: &str) -> bool {
    body(reading)
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|letters| ABBREVIATIONS.contains(&letters))
}

pub fn stuck_letters(reading: &str) -> usize {
    let letters: Vec<char> = body(reading).chars().collect();
    let is_w = |index: Option<usize>| {
        index
            .and_then(|index| letters.get(index))
            .is_some_and(|&c| c == 'w')
    };
    letters
        .iter()
        .enumerate()
        .filter(|&(index, &c)| {
            c.is_ascii_lowercase()
                && !(c == 'w' && (is_w(index.checked_sub(1)) || is_w(index.checked_add(1))))
        })
        .count()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub before: String,
    pub after: String,
}

impl Edit {
    pub fn between(from: &str, to: &str) -> Self {
        let from: Vec<char> = from.chars().collect();
        let to: Vec<char> = to.chars().collect();
        let head = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
        let tail = from
            .iter()
            .rev()
            .zip(to.iter().rev())
            .take_while(|(a, b)| a == b)
            .count()
            .min(from.len().saturating_sub(head))
            .min(to.len().saturating_sub(head));
        Self {
            before: from[..from.len() - tail].iter().collect(),
            after: to[..to.len() - tail].iter().collect(),
        }
    }

    pub fn apply(&self, keys: &str) -> Option<String> {
        keys.strip_prefix(self.before.as_str())
            .map(|rest| format!("{}{rest}", self.after))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Tuning {
    pub length_bonus: f32,
    pub search_below: f32,
    pub adopt: f32,
    pub adopt_first: f32,
    pub keep: f32,
    pub budget_ms: u64,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            length_bonus: 3.0,
            search_below: -3.5,
            adopt: 9.0,
            adopt_first: 12.0,
            keep: 6.0,
            budget_ms: if cfg!(debug_assertions) { 0 } else { 40 },
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Trace {
    pub searched: bool,
    pub tried: usize,
    pub best_delta: Option<f32>,
    pub best_keys: Option<String>,
    pub per_character: Option<f32>,
    pub micros: u128,
}

fn neighbors(key: char) -> &'static str {
    match key {
        'q' => "wa",
        'w' => "qeas",
        'e' => "wrsd",
        'r' => "etdf",
        't' => "ryfg",
        'y' => "tugh",
        'u' => "yihj",
        'i' => "uojk",
        'o' => "ipkl",
        'p' => "ol",
        'a' => "qwsz",
        's' => "awedxz",
        'd' => "serfcx",
        'f' => "drtgvc",
        'g' => "ftyhbv",
        'h' => "gyujnb",
        'j' => "huikmn",
        'k' => "jiolm",
        'l' => "kop",
        'z' => "asx",
        'x' => "zsdc",
        'c' => "xdfv",
        'v' => "cfgb",
        'b' => "vghn",
        'n' => "bhjm",
        'm' => "njk",
        _ => "",
    }
}

pub fn is_romaji(keys: &str) -> bool {
    !keys.is_empty()
        && keys
            .chars()
            .all(|c| c.is_ascii_lowercase() || matches!(c, '-' | ',' | '.'))
}

pub fn nn_vowel(keys: &str) -> Vec<String> {
    let letters: Vec<char> = keys.chars().collect();
    let mut result = Vec::new();
    for at in 0..letters.len() {
        let is = |offset: usize, f: &dyn Fn(char) -> bool| {
            letters
                .get(at.saturating_add(offset))
                .copied()
                .is_some_and(f)
        };
        let after_n = at > 0 && letters.get(at - 1) == Some(&'n');
        if letters[at] == 'n'
            && !after_n
            && is(1, &|c| c == 'n')
            && is(2, &|c| matches!(c, 'a' | 'i' | 'u' | 'e' | 'o'))
        {
            let mut copy = letters.clone();
            copy.insert(at, 'n');
            result.push(copy.into_iter().collect());
        }
    }
    result
}

pub fn variants(keys: &str, stuck: usize) -> Vec<String> {
    let length = keys.chars().count();
    variants_in(
        keys,
        stuck.saturating_sub(BEFORE),
        stuck.saturating_add(AFTER).min(length),
    )
}

pub fn variants_in(keys: &str, start: usize, end: usize) -> Vec<String> {
    interleave(variant_kinds(keys, start, end))
}

pub fn interleave(lists: Vec<Vec<String>>) -> Vec<String> {
    let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
    (0..longest)
        .flat_map(|index| {
            lists
                .iter()
                .filter_map(move |list| list.get(index).cloned())
        })
        .collect()
}

pub fn variant_kinds(keys: &str, start: usize, end: usize) -> Vec<Vec<String>> {
    let keys: Vec<char> = keys.chars().collect();
    let end = end.min(keys.len());
    let edited = |edit: &dyn Fn(&mut Vec<char>)| {
        let mut copy = keys.clone();
        edit(&mut copy);
        copy.into_iter().collect::<String>()
    };
    let mut swapped = Vec::new();
    for at in start..end {
        if at.saturating_add(1) < keys.len() {
            swapped.push(edited(&|copy| copy.swap(at, at.saturating_add(1))));
        }
    }
    let mut replaced = Vec::new();
    for (at, &key) in keys.iter().enumerate().take(end).skip(start) {
        for other in neighbors(key).chars() {
            replaced.push(edited(&|copy| {
                if let Some(slot) = copy.get_mut(at) {
                    *slot = other;
                }
            }));
        }
    }
    let mut added = Vec::new();
    for key in ['a', 'i', 'u', 'e', 'o', 'n'] {
        for at in start..=end {
            added.push(edited(&|copy| copy.insert(at.min(copy.len()), key)));
        }
    }
    let mut removed = Vec::new();
    for at in start..end {
        removed.push(edited(&|copy| {
            copy.remove(at);
        }));
    }
    let mut doubled = Vec::new();
    for (at, &key) in keys.iter().enumerate().take(end).skip(start) {
        if key.is_ascii_lowercase() && !matches!(key, 'a' | 'i' | 'u' | 'e' | 'o' | 'n') {
            doubled.push(edited(&|copy| copy.insert(at, key)));
        }
    }
    vec![swapped, replaced, added, removed, doubled]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abbreviations_are_not_mistakes() {
        assert!(!is_suspicious("konopcde", "このpcで"));
        assert!(!is_suspicious("tvwomiru", "tvをみる"));
        assert!(is_suspicious("arigatpu", "ありがtぷ"));
    }
}
