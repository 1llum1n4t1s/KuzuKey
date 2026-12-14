//! ローマ字の打ち間違いの補正に使う、打鍵の直し方。
//!
//! 読みの途中にアルファベットが残ったとき（正しく打った日本語では起きない）だけ、その近くの打鍵を
//! 直した読みを作る。正しく打った入力の変換は変えない。

/// 直す範囲。アルファベットが残ると分かった打鍵から、前後に何打ぶんか。
const BEFORE: usize = 4;
const AFTER: usize = 1;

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
    let body = body(reading);
    // 打ちかけのローマ字は 2 文字まで（"ky" など）。それより長いのは英単語などとみなす
    if reading.len().saturating_sub(body.len()) > 2 {
        return false;
    }
    let letters: Vec<char> = body.chars().collect();
    let is_w = |index: Option<usize>| {
        index
            .and_then(|index| letters.get(index))
            .is_some_and(|&c| c == 'w')
    };
    let stuck = letters
        .iter()
        .enumerate()
        .filter(|&(index, &c)| {
            c.is_ascii_lowercase()
                && !(c == 'w' && (is_w(index.checked_sub(1)) || is_w(index.checked_add(1))))
        })
        .count();
    (1..=2).contains(&stuck)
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

/// `stuck`（アルファベットが残ると分かった打鍵までの数）の近くを 1 か所だけ直した打鍵の一覧。
/// 入れ替え・隣のキー・母音などの抜け・余計な 1 打の順。
pub fn variants(keys: &str, stuck: usize) -> Vec<String> {
    let keys: Vec<char> = keys.chars().collect();
    let start = stuck.saturating_sub(BEFORE);
    let end = stuck.saturating_add(AFTER).min(keys.len());
    let edited = |edit: &dyn Fn(&mut Vec<char>)| {
        let mut copy = keys.clone();
        edit(&mut copy);
        copy.into_iter().collect::<String>()
    };
    let mut result = Vec::new();
    for at in start..end {
        if at.saturating_add(1) < keys.len() {
            result.push(edited(&|copy| copy.swap(at, at.saturating_add(1))));
        }
    }
    for (at, &key) in keys.iter().enumerate().take(end).skip(start) {
        for other in neighbors(key).chars() {
            result.push(edited(&|copy| {
                if let Some(slot) = copy.get_mut(at) {
                    *slot = other;
                }
            }));
        }
    }
    for at in start..=end {
        for added in ['a', 'i', 'u', 'e', 'o', 'n'] {
            result.push(edited(&|copy| copy.insert(at.min(copy.len()), added)));
        }
    }
    for at in start..end {
        result.push(edited(&|copy| {
            copy.remove(at);
        }));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_cover_the_four_kinds_of_mistakes() {
        // 入れ替え、隣のキー、抜け、余計な 1 打
        assert!(variants("knonichiha", 2).contains(&"konnichiha".to_string()));
        assert!(variants("arigatpu", 6).contains(&"arigatou".to_string()));
        assert!(variants("knnichiha", 2).contains(&"konnichiha".to_string()));
        assert!(variants("kyoun", 5).contains(&"kyou".to_string()));
    }
}
