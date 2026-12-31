//! ローマ字の打ち間違いの補正に使う、打鍵の直し方。
//!
//! 読みの途中にアルファベットが残ったとき（正しく打った日本語では起きない）だけ、その近くの打鍵を
//! 直した読みを作る。正しく打った入力の変換は変えない。

/// 直す範囲。アルファベットが残ると分かった打鍵から、前後に何打ぶんか。
const BEFORE: usize = 4;
const AFTER: usize = 1;

/// 日本語の中にそのまま打つ、2 文字の略語と単位。母音が無いのでローマ字の途中に残る。
const ABBREVIATIONS: [&str; 16] = [
    "pc", "tv", "db", "cd", "hp", "gb", "mb", "kb", "tb", "kg", "km", "cm", "mg", "ml", "hz", "vr",
];

/// 読みの末尾の、打ちかけのアルファベットを除いた部分。
pub fn body(reading: &str) -> &str {
    reading.trim_end_matches(|c: char| c.is_ascii_alphabetic())
}

/// 読みの途中にアルファベットが残っているか（打ち間違いの疑い）。
/// 続けて打った「w」（笑い）は数えない。3 文字以上残るのは、英単語などとみなす。
pub fn is_suspicious(keys: &str, reading: &str) -> bool {
    if keys.chars().any(|c| c.is_ascii_uppercase()) {
        return false;
    }
    if reading.len().saturating_sub(body(reading).len()) > 2 {
        return false;
    }
    (1..=2).contains(&stuck_letters(reading)) && !has_abbreviation(reading)
}

/// 読みに残ったアルファベットのひと続きに、よく使う略語（「このpcで」）があるか。
fn has_abbreviation(reading: &str) -> bool {
    body(reading)
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|letters| ABBREVIATIONS.contains(&letters))
}

/// 読み（打ちかけを除く）の途中に残ったアルファベットの数。続けて打った「w」は数えない。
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

/// 全部かなになる打ち間違いの直し方。打鍵の先頭から `before` までを `after` に直す。
/// `before` までの打鍵が変わらない間は、あとの打鍵にも同じ直し方を当てる。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub before: String,
    pub after: String,
}

impl Edit {
    /// `from` を 1 か所直したものが `to` のときの直し方。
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

    /// 打鍵の先頭が `before` なら、`after` に直した打鍵。
    pub fn apply(&self, keys: &str) -> Option<String> {
        keys.strip_prefix(self.before.as_str())
            .map(|rest| format!("{}{rest}", self.after))
    }
}

/// 全部かなになる打ち間違いの補正の点数（`engine/correction.rs`）。
/// 点数は辞書の評価値（大きいほど自然。1 字あたりおよそ -0.5〜-3）。
#[derive(Clone, Copy, Debug)]
pub struct Tuning {
    /// 読みが 1 字長いほど足す点（読みの長さによる評価値の偏りを直す）
    pub length_bonus: f32,
    /// 打ったとおりの変換の 1 字あたりの点がこれより悪いときだけ、直し方を探す
    pub search_below: f32,
    /// 直した読みを採る、長さを補正した点数の差
    pub adopt: f32,
    /// 直した読みを先頭に置く、点数の差
    pub adopt_first: f32,
    /// 採った直し方を後の打鍵にも当て続ける、点数の差
    pub keep: f32,
    /// 1 打の探索にかける時間の上限（ミリ秒。0 は上限なし）。超えたら、試した分の中から選ぶ。
    /// デバッグビルドは変換が遅く、試す数が時間で変わるとテストが揺れるので、上限を付けない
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

/// 直前の補正の探索の記録（計測用）。
#[derive(Clone, Debug, Default)]
pub struct Trace {
    /// 探索した（打ったとおりの変換が悪かった）か
    pub searched: bool,
    /// 探索で試した読みの数
    pub tried: usize,
    /// 試した中で最も良い読みの、点数の差
    pub best_delta: Option<f32>,
    /// 試した中で最も良い読みの打鍵
    pub best_keys: Option<String>,
    /// 打ったとおりの変換の 1 字あたりの点
    pub per_character: Option<f32>,
    /// 探索にかかった時間（マイクロ秒）
    pub micros: u128,
}

/// QWERTY の隣のキー。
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

/// 打鍵が、小文字のローマ字と長音・読点・句点だけか（全部かなになる打ち間違いを探せる打鍵か）。
pub fn is_romaji(keys: &str) -> bool {
    !keys.is_empty()
        && keys
            .chars()
            .all(|c| c.is_ascii_lowercase() || matches!(c, '-' | ',' | '.'))
}

/// 「nn」に母音が続く打鍵（「konnichiha」は「こんいちは」になる）の、「n」を 1 つ足した打鍵の一覧。
/// ローマ字入力は「nn」を「ん」にするので、「こんにちは」は「konnnichiha」と打つ。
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

/// `stuck`（アルファベットが残ると分かった打鍵までの数）の近くを 1 か所だけ直した打鍵の一覧。
/// 入れ替え・隣のキー・母音などの抜け・余計な 1 打の順。
pub fn variants(keys: &str, stuck: usize) -> Vec<String> {
    let length = keys.chars().count();
    variants_in(
        keys,
        stuck.saturating_sub(BEFORE),
        stuck.saturating_add(AFTER).min(length),
    )
}

/// 打鍵の `start..end` を 1 か所だけ直した打鍵の一覧。
/// 入れ替え・隣のキー・母音などの抜け・余計な 1 打の順。
pub fn variants_in(keys: &str, start: usize, end: usize) -> Vec<String> {
    interleave(variant_kinds(keys, start, end))
}

/// 種類ごとの直し方の一覧を、種類をまたいで 1 つずつ交互に並べる（上限で後ろの種類が落ちないように）。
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

/// `variants_in` を、直し方の種類（入れ替え・隣のキー・抜け・余計な 1 打・重ね忘れ）ごとに分けたもの。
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

    #[test]
    fn variants_cover_the_four_kinds_of_mistakes() {
        assert!(variants("knonichiha", 2).contains(&"konnichiha".to_string()));
        assert!(variants("arigatpu", 6).contains(&"arigatou".to_string()));
        assert!(variants("knnichiha", 2).contains(&"konnichiha".to_string()));
        assert!(variants("kyoun", 5).contains(&"kyou".to_string()));
    }
}
