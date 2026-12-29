//! 辞書だけの変換が片仮名にする語は、Zenzai が英字の表記（「ぼっくす」の「BOX」）を選んでも片仮名を先頭にする。
//! 「しーえむ」の「CM」や「らんけーぶる」の「LANケーブル」のように、辞書も英字にするものは変えない。
//! 「プリズム1から」の続きの「ぷりずむにせ」で Zenzai が選ぶ「プリズム2せ」も、辞書が「に」と読むなら「に」を先頭にする。

use kana_kanji_converter::converter_api::candidate::Candidate;
use kana_kanji_converter::dictionary_management::entry::{DicdataElement, DicdataElementMetadata};

use super::*;

impl Engine {
    /// 先頭の候補の英字の語を片仮名に、助詞の「に」などの誤変換の数をかなに替えた候補を先頭にする。元の候補は次に残す。
    pub(super) fn prefer_dictionary_spelling(
        &mut self,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        if !self.uses_zenzai() || suggestions.is_empty() {
            return;
        }
        let Some((_, wire, top)) = self.last_candidates.first() else {
            return;
        };
        let (wire, top) = (*wire, top.clone());
        if !reads_as(&top, reading) {
            return;
        }
        let Some(candidate) = self.in_dictionary_spelling(&top) else {
            return;
        };
        let text = construct_candidate_string(&candidate, &characters(reading));
        // `suggestions` と `last_candidates` は同じ順に並ぶ
        if let Some(index) = suggestions.iter().position(|s| s.text == text) {
            suggestions.remove(index);
            self.last_candidates.remove(index);
        }
        suggestions.insert(
            0,
            proto::Suggestion {
                text: text.clone(),
                subtext: String::new(),
                corresponding_count: wire,
                learned: learned(&candidate),
                reading: reading.to_string(),
                note: String::new(),
            },
        );
        self.last_candidates.insert(0, (text, wire, candidate));
        self.reordered = true;
    }

    /// 英字の語のうち、同じ範囲を辞書だけの変換が片仮名の 1 語にしているものを、その語に、
    /// 助詞などにしている 1 桁の数（`digits::strays`）を、その語に替えた候補。続きの無い数は、番号かもしれないので残す。
    /// 替える語が無ければ None。
    pub(super) fn in_dictionary_spelling(&mut self, candidate: &Candidate) -> Option<Candidate> {
        let dictionary = self.dictionary_top.clone()?;
        let mut replacement = candidate.clone();
        let mut replaced = false;
        let mut start = String::new();
        let mut strays = digits::strays(self.word_before(), &candidate.data, None);
        strays.pop();
        strays.push(false);
        for (element, stray) in replacement.data.iter_mut().zip(strays) {
            let ruby = element.ruby.clone();
            if stray {
                let kana = ruby.to_hiragana();
                if let Some(word) = word_at(&dictionary, &start, &ruby, &kana) {
                    *element = word.clone();
                    replaced = true;
                }
            } else if is_english(element) {
                if let Some(word) = word_at(&dictionary, &start, &ruby, &ruby)
                    .filter(|_| self.ranks_katakana_first(element))
                {
                    *element = word.clone();
                    replaced = true;
                }
            }
            start.push_str(&ruby);
        }
        if !replaced {
            return None;
        }
        replacement.text = replacement.data.iter().map(|e| e.word.as_str()).collect();
        Some(replacement)
    }

    /// 標準の辞書が、`element` の読みのままの片仮名を、同じつづりの英字より上に置いているか。
    /// 文字の名前を並べた読みの略語（「えむあい」の「MI」）などは、英字のほうが上にある。
    fn ranks_katakana_first(&mut self, element: &DicdataElement) -> bool {
        let words = self.converter.standard_words(&element.ruby);
        let best = |spelling: &str| {
            words
                .iter()
                // 大文字と小文字だけが違う表記は、同じ語とみなす
                .filter(|word| word.word.eq_ignore_ascii_case(spelling))
                .map(DicdataElement::value)
                .max_by(f32::total_cmp)
        };
        matches!(
            (best(&element.ruby), best(&element.word)),
            (Some(katakana), Some(english)) if katakana > english
        )
    }
}

/// かなの読みで引いた英字の語か。学習した語とユーザー辞書の語は、利用者が選んだ表記なので除く。
fn is_english(element: &DicdataElement) -> bool {
    element.word.starts_with(|c: char| c.is_ascii_alphabetic())
        && element.word.is_ascii()
        && !element.ruby.is_ascii()
        && !element
            .metadata
            .contains(DicdataElementMetadata::IS_LEARNED)
        && !element
            .metadata
            .contains(DicdataElementMetadata::IS_FROM_USER_DICTIONARY)
}

/// `candidate` の、読み `start` のすぐ後にある、読みが `ruby` で表記が `spelling` の語。
fn word_at<'a>(
    candidate: &'a Candidate,
    start: &str,
    ruby: &str,
    spelling: &str,
) -> Option<&'a DicdataElement> {
    let mut before = String::new();
    candidate.data.iter().find(|element| {
        let found = before == start && element.ruby == ruby && element.word == spelling;
        before.push_str(&element.ruby);
        found
    })
}
