//! 校正支援。先頭の候補に誤りを見つけたら、直した候補を 2 番目に足す（打ったとおりの候補は変えない）。

use super::*;

/// 配布する辞書。学習とユーザー辞書の語は使わない。
struct Standard<'a>(&'a mut KanaKanjiConverter);

impl proofread::Dictionary for Standard<'_> {
    fn words(&mut self, ruby: &str) -> Vec<DicdataElement> {
        self.0.standard_words(ruby)
    }

    fn neighbor(&self, left: &DicdataElement, right: &DicdataElement) -> f32 {
        self.0.neighbor_value(left, right)
    }
}

/// かなのまま覚えた「たべれる」は 1 語なので、品詞が分からない。同じ読みの次の候補（「食べれる」）の
/// 区切りと品詞を、表記をかなにして借りる。借りなくてよいか、借りる相手が無ければ None。
fn kana_words(
    first: &Candidate,
    others: &[(String, i32, Candidate)],
) -> Option<Vec<DicdataElement>> {
    let [only] = first.data.as_slice() else {
        return None;
    };
    if only.word != proofread::kana(&only.ruby) {
        return None;
    }
    let words = &others
        .iter()
        .map(|(_, _, candidate)| &candidate.data)
        .find(|data| {
            data.len() > 1
                && data
                    .iter()
                    .map(|word| word.ruby.as_str())
                    .collect::<String>()
                    == only.ruby
        })?;
    Some(
        words
            .iter()
            .map(|word| DicdataElement {
                word: proofread::kana(&word.ruby),
                ..word.clone()
            })
            .collect(),
    )
}

impl Engine {
    /// 先頭の候補の表記を直した候補を、2 番目に置く。同じ文字列の候補がすでにあれば、それを動かす。
    /// 新しく足した候補は語を持たないので、確定しても学習しない（打った読みと合わないため）。
    pub(super) fn add_proofreading(&mut self, suggestions: &mut Vec<proto::Suggestion>) {
        let (Some(first), Some((_, wire, candidate))) =
            (suggestions.first(), self.last_candidates.first())
        else {
            return;
        };
        let data = self
            .last_candidates
            .get(1..)
            .and_then(|others| kana_words(candidate, others))
            .unwrap_or_else(|| candidate.data.clone());
        let Some(fix) = proofread::fix(&first.text, &data, &mut Standard(&mut self.converter))
            .filter(|fix| self.settings.charset.allows(&fix.text))
        else {
            return;
        };
        let note = fix.kind.label().to_string();
        // `suggestions` と `last_candidates` は同じ順に並ぶ
        let existing = suggestions
            .iter()
            .position(|s| s.text == fix.text)
            .filter(|&at| at < self.last_candidates.len());
        let (mut suggestion, last) = match existing {
            Some(at) => (suggestions.remove(at), self.last_candidates.remove(at)),
            None => {
                let mut unlearned = candidate.clone();
                unlearned.data.clear();
                let suggestion = proto::Suggestion {
                    text: fix.text.clone(),
                    subtext: first.subtext.clone(),
                    corresponding_count: first.corresponding_count,
                    learned: false,
                    reading: String::new(),
                    note: String::new(),
                };
                (suggestion, (fix.text, *wire, unlearned))
            }
        };
        suggestion.note = note;
        suggestions.insert(1, suggestion);
        self.last_candidates.insert(1, last);
    }

    /// 文節の 0 番目の候補（区切ったときの文字列）を直した候補を、そのすぐ後ろに置く。
    pub(super) fn proofread_clause(&mut self, unit: &mut Unit) {
        let Some(first) = unit.choices.first().filter(|choice| !choice.literal) else {
            return;
        };
        let data = first
            .candidate
            .as_ref()
            .map_or(&[][..], |candidate| candidate.data.as_slice());
        if let Some(fix) = proofread::fix(&first.text, data, &mut Standard(&mut self.converter))
            .filter(|fix| self.settings.charset.allows(&fix.text))
        {
            unit.insert_note(Choice {
                text: fix.text,
                candidate: None,
                literal: false,
                note: fix.kind.label(),
            });
        }
    }
}
