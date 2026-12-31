//! 「〜にしよう」「〜としよう」で終わる入力は、「〜に使用」ではなく「〜にしよう」を先頭にする（ADR-047）。
//! 辞書も Zenzai もサ変名詞の「使用」を強く選ぶので、点数ではなく並びを直す。
//! Zenzai を使わないときの「になった」が「担った」になるのも、左の文章を見て直す（ADR-067）。

use kana_kanji_converter::dictionary_management::entry::DicdataElementMetadata;

use super::{proto, Engine};

/// 「しよう」の前にあると、意向の形とみなす助詞。「で使用」「を使用」はよく打つので入れない
const PARTICLES: [char; 2] = ['に', 'と'];
/// 「しよう」の後ろに付いても、文の終わりとみなす読み
const ENDINGS: [&str; 9] = ["", "か", "かな", "ね", "よ", "。", "！", "？", "か？"];
/// 「になった」の前にあると、「担った」とみなす助詞。助詞の後に「になった」は続かない
const BEFORE_CARRYING: [char; 5] = ['を', 'が', 'は', 'も', 'で'];
/// 「しよう」と打ったときに先頭に出る同じ読みの語
const NOUNS: [&str; 4] = ["使用", "仕様", "試用", "私用"];

impl Engine {
    /// 左の文章の終わり。直前に確定した単語があれば、それを使う（`set_context` は、合わない単語を
    /// 捨てる。部分確定の後は、受け取った文章より新しい）。
    pub(super) fn left_text(&self) -> &str {
        self.left
            .last()
            .map_or(&self.context, |element| element.word.as_str())
    }

    /// `reading` が助詞と「しよう」で終わるときは、ひらがなの「しよう」の候補を先頭にする。
    /// 助詞までを確定してから打った「しよう」は、左の文章の終わりを見る。
    /// 助詞と名詞を続けて覚えた候補（「電源に使用」）は動かさない。
    pub(super) fn prefer_volitional(
        &mut self,
        reading: &str,
        suggestions: &mut [proto::Suggestion],
    ) {
        let Some((before, ending)) = reading.rsplit_once("しよう") else {
            return;
        };
        let left = if before.is_empty() {
            self.left_text()
        } else {
            before
        };
        if !ENDINGS.contains(&ending) || !left.ends_with(PARTICLES) {
            return;
        }
        let Some(first) = suggestions.first() else {
            return;
        };
        let Some((noun, (stem, _))) = NOUNS
            .iter()
            .find_map(|noun| Some((noun, first.text.rsplit_once(noun)?)))
        else {
            return;
        };
        if stem.ends_with(PARTICLES) && self.learned_phrase(&format!("{}{noun}", last_char(stem))) {
            return;
        }
        let wanted = format!("{stem}しよう{ending}");
        let Some(index) = suggestions.iter().position(|s| s.text == wanted) else {
            return;
        };
        if let Some(front) = suggestions.get_mut(..=index) {
            front.rotate_right(1);
        }
        if let Some(front) = self.last_candidates.get_mut(..=index) {
            front.rotate_right(1);
        }
        self.reordered = true;
    }

    /// Zenzai を使わない変換は左の文章を見ないので、「有効」の後の「になった」を「担った」にする。
    /// 助詞の後でなければ、「になった」を先頭にする。
    pub(super) fn prefer_becoming(
        &mut self,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        if self.uses_zenzai()
            || !reading.starts_with("になっ")
            || self.left_text().ends_with(BEFORE_CARRYING)
        {
            return;
        }
        let (Some(first), Some((text, wire, candidate))) =
            (suggestions.first(), self.last_candidates.first())
        else {
            return;
        };
        let Some(rest) = text.strip_prefix("担っ") else {
            return;
        };
        let wanted = format!("になっ{rest}");
        let mut candidate = candidate.clone();
        let Some(word) = candidate.data.first_mut() else {
            return;
        };
        let Some(ending) = word.word.strip_prefix("担っ") else {
            return;
        };
        word.word = format!("になっ{ending}");
        candidate.text = format!(
            "になっ{}",
            candidate.text.strip_prefix("担っ").unwrap_or(rest)
        );
        let suggestion = proto::Suggestion {
            text: wanted.clone(),
            learned: false,
            ..first.clone()
        };
        let entry = (wanted.clone(), *wire, candidate);
        if let Some(index) = suggestions.iter().position(|s| s.text == wanted) {
            suggestions.remove(index);
            if index < self.last_candidates.len() {
                self.last_candidates.remove(index);
            }
        }
        suggestions.insert(0, suggestion);
        self.last_candidates.insert(0, entry);
        self.reordered = true;
    }
}

impl Engine {
    /// 先頭の候補に、`phrase` をまとめて覚えた語があるか。
    fn learned_phrase(&self, phrase: &str) -> bool {
        self.last_candidates
            .first()
            .is_some_and(|(_, _, candidate)| {
                candidate.data.iter().any(|element| {
                    element
                        .metadata
                        .contains(DicdataElementMetadata::IS_LEARNED)
                        && element.word.contains(phrase)
                })
            })
    }
}

/// `text` の最後の 1 文字。
fn last_char(text: &str) -> &str {
    text.char_indices()
        .next_back()
        .and_then(|(at, _)| text.get(at..))
        .unwrap_or_default()
}
