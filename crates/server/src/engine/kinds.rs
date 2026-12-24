//! 読みをそのまま書いた候補（ひらがな・全角カタカナ・半角カタカナ・ローマ字）の出し入れ。

use kana_kanji_converter::converter_api::width_transform::fullwidth_to_halfwidth;

use super::*;

impl Engine {
    /// 候補に使えない文字を含むものと、英単語の切れ目がおかしいものを除く。
    pub(super) fn usable(&self, mut candidates: Vec<Candidate>) -> Vec<Candidate> {
        let charset = self.settings.charset;
        candidates.retain(|candidate| {
            // 英単語のすぐ後の「ー」「ン」「ッ」（computerー、meatyン具）は、読みの途中で英単語に区切ったもの
            let cut = candidate.data.windows(2).any(|pair| {
                pair[0].word.ends_with(|c: char| c.is_ascii_alphabetic())
                    && pair[1].word.starts_with(['ー', 'ン', 'ッ'])
            });
            !cut && charset.allows(&candidate.text)
        });
        candidates
    }

    /// 設定で出さないことにした、読みのままの候補か。
    pub(super) fn is_hidden_kana(&self, text: &str, reading: &str) -> bool {
        let settings = &self.settings;
        if (settings.hiragana && settings.katakana && settings.half_katakana) || !has_kana(reading)
        {
            return false;
        }
        (!self.settings.hiragana && text == reading)
            || (!self.settings.katakana && text == reading.to_katakana())
            || (!self.settings.half_katakana && text == half_katakana(reading))
    }

    /// 出さない種類の候補を除き、ローマ字の候補を足す。先頭の候補は、入力の表示になるので除かない。
    pub(super) fn apply_kinds(
        &mut self,
        keys: &str,
        reading: &str,
        shown: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        // `suggestions` と `last_candidates` は同じ順に並ぶ
        for index in (1..suggestions.len().min(self.last_candidates.len())).rev() {
            let hidden = suggestions.get(index).is_some_and(|s| {
                self.is_hidden_kana(&s.text, reading) || self.is_hidden_kana(&s.text, shown)
            });
            if hidden {
                suggestions.remove(index);
                self.last_candidates.remove(index);
            }
        }
        if !self.settings.romaji || !has_kana(reading) {
            return;
        }
        let Some((_, _, first)) = self.last_candidates.first() else {
            return;
        };
        let text = romaji(keys);
        if suggestions.iter().any(|s| s.text == text) {
            return;
        }
        // 語を持たないので、確定しても学習しない
        let mut candidate = first.clone();
        candidate.data.clear();
        let length = self.composing_text.input().len();
        candidate.composing_count =
            ComposingCount::InputCount(isize::try_from(length).unwrap_or(isize::MAX));
        let wire = i32::try_from(length).unwrap_or(i32::MAX);
        // 読みのままの候補の並びの最後（無ければ末尾）に置く
        let at = suggestions
            .iter()
            .rposition(|s| is_kana(&s.text, reading) || is_kana(&s.text, shown))
            .map_or(suggestions.len(), |at| at + 1)
            .min(self.last_candidates.len());
        self.last_candidates
            .insert(at, (text.clone(), wire, candidate));
        suggestions.insert(
            at,
            proto::Suggestion {
                text,
                subtext: String::new(),
                corresponding_count: wire,
                learned: false,
                reading: String::new(),
                note: String::new(),
            },
        );
    }
}

/// 読みをそのまま、ひらがなかカタカナ（半角も）で書いたものか。
pub(super) fn is_kana(text: &str, reading: &str) -> bool {
    text == reading || text == reading.to_katakana() || text == half_katakana(reading)
}

/// かなを含む読みか（数字や記号だけの読みは、かなの候補として扱わない）。
pub(super) fn has_kana(reading: &str) -> bool {
    reading.to_hiragana() != reading.to_katakana()
}

pub(super) fn half_katakana(reading: &str) -> String {
    fullwidth_to_halfwidth(&reading.to_katakana(), false)
}

/// 打った文字。全角で届く記号と数字は、打ったキーの半角に戻す。
pub(super) fn romaji(keys: &str) -> String {
    keys.chars()
        .map(|c| match c {
            'ー' => '-',
            '、' => ',',
            '。' => '.',
            '「' => '[',
            '」' => ']',
            '・' => '/',
            '　' => ' ',
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(u32::from(c) - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect()
}
