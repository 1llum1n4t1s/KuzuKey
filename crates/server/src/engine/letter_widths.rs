//! 読みに残った英字の幅。続けて打った「w」（笑い）は全角を先頭にし、英字だけの読みには全角の候補も足す。

use super::*;

impl Engine {
    /// 続けて打った「w」を全角にし、先頭の候補は半角のものも次に残す。それ以外の英字だけの読みには、
    /// 全角の候補を 2 番目に足す。
    pub(super) fn add_wide_letters(
        &mut self,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        let laughs = reading.contains("ww");
        if !laughs && !is_letters(reading) {
            return;
        }
        let (Some(first), Some(last)) =
            (suggestions.first().cloned(), self.last_candidates.first())
        else {
            return;
        };
        let (text, wire, candidate) = last.clone();
        let mut other = widened(&text);
        if laughs {
            let pairs: Vec<_> = suggestions
                .drain(..)
                .zip(self.last_candidates.drain(..))
                .collect();
            for (mut suggestion, (text, wire, candidate)) in pairs {
                let text = wide_laughs(&text);
                if suggestions.iter().any(|s| s.text == text) {
                    continue;
                }
                suggestion.text.clone_from(&text);
                let candidate = with_words(&candidate, wide_laughs);
                suggestions.push(suggestion);
                self.last_candidates.push((text, wire, candidate));
            }
            let changed = suggestions.first().is_some_and(|s| s.text != text);
            self.reordered |= changed;
            // 学習した全角の候補が先頭のときも、半角を選べるようにする
            other = half_laughs(&text);
        } else if first.text != text || !is_letters(&text) {
            return;
        }
        if suggestions.iter().any(|s| s.text == other) {
            return;
        }
        let candidate = if laughs {
            with_words(&candidate, half_laughs)
        } else {
            with_words(&candidate, widened)
        };
        let at = 1.min(suggestions.len()).min(self.last_candidates.len());
        self.last_candidates
            .insert(at, (other.clone(), wire, candidate));
        suggestions.insert(
            at,
            proto::Suggestion {
                text: other,
                learned: false,
                ..first
            },
        );
    }
}

impl Unit {
    /// 英字だけの読みの文節に、全角の候補を足す。
    pub(super) fn add_wide_letters(&mut self) {
        if !is_letters(&self.reading) {
            return;
        }
        let Some(choice) = self.choices.iter().find(|choice| is_letters(&choice.text)) else {
            return;
        };
        let text = widened(&choice.text);
        if self.choices.iter().any(|choice| choice.text == text) {
            return;
        }
        let choice = Choice {
            candidate: choice.candidate.as_ref().map(|c| with_words(c, widened)),
            text,
            literal: false,
            note: "",
        };
        let at = 1.min(self.choices.len());
        if self.selected >= at {
            self.selected += 1;
        }
        self.choices.insert(at, choice);
    }
}

fn is_letters(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphabetic())
}

/// 英字を全角にしたもの。
fn widened(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' => char::from_u32(u32::from(c) + 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect()
}

/// 2 つ以上続く半角の「w」を全角にしたもの。ほかの半角の文字に続くもの（「www.」など）は変えない。
fn wide_laughs(text: &str) -> String {
    let mut result = String::new();
    for run in text
        .chars()
        .collect::<Vec<_>>()
        .chunk_by(|a, b| a.is_ascii() == b.is_ascii())
    {
        let laugh = run.len() >= 2 && run.iter().all(|&c| c == 'w');
        result.extend(run.iter().map(|&c| if laugh { 'ｗ' } else { c }));
    }
    result
}

fn half_laughs(text: &str) -> String {
    text.replace('ｗ', "w")
}

/// `candidate` の表記の幅を `convert` で変えたもの。`convert` は字数を変えない。
fn with_words(candidate: &Candidate, convert: impl Fn(&str) -> String) -> Candidate {
    let mut candidate = candidate.clone();
    let joined: String = candidate.data.iter().map(|e| e.word.as_str()).collect();
    let converted = convert(&joined);
    let mut rest = converted.chars();
    for element in &mut candidate.data {
        let count = element.word.chars().count();
        element.word = rest.by_ref().take(count).collect();
    }
    candidate.text = convert(&candidate.text);
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_run_of_w_on_its_own_is_a_laugh() {
        for (text, expected) in [
            ("www", "ｗｗｗ"),
            ("すごいww", "すごいｗｗ"),
            ("wwすごい", "ｗｗすごい"),
            ("すごいw", "すごいw"),
            ("www.example", "www.example"),
            ("awww", "awww"),
        ] {
            assert_eq!(wide_laughs(text), expected);
        }
    }
}
