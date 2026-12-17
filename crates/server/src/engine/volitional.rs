//! 「〜にしよう」「〜としよう」で終わる入力は、「〜に使用」ではなく「〜にしよう」を先頭にする（ADR-047）。
//! 辞書も Zenzai もサ変名詞の「使用」を強く選ぶので、点数ではなく並びを直す。

use kana_kanji_converter::dictionary_management::entry::DicdataElementMetadata;

use super::{proto, Engine};

/// 「しよう」の前にあると、意向の形とみなす助詞。「で使用」「を使用」はよく打つので入れない
const PARTICLES: [char; 2] = ['に', 'と'];
/// 「しよう」の後ろに付いても、文の終わりとみなす読み
const ENDINGS: [&str; 9] = ["", "か", "かな", "ね", "よ", "。", "！", "？", "か？"];
/// 「しよう」と打ったときに先頭に出る同じ読みの語
const NOUNS: [&str; 4] = ["使用", "仕様", "試用", "私用"];

impl Engine {
    /// 左の文章の終わり。直前に確定した単語があれば、それを使う（`set_context` は、合わない単語を
    /// 捨てる。部分確定の後は、受け取った文章より新しい）。
    fn left_text(&self) -> &str {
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
        self.volitional = false;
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
        // 名詞の後ろは `ending` の読みに当たる（「使用下」は「しようか」）
        let Some((noun, (stem, _))) = NOUNS
            .iter()
            .find_map(|noun| Some((noun, first.text.rsplit_once(noun)?)))
        else {
            return;
        };
        // 名詞だけを覚えていても動かす（「電力を使用する」で覚えた「使用」が、どの文にも効くため）
        if stem.ends_with(PARTICLES) && self.learned_phrase(&format!("{}{noun}", last_char(stem))) {
            return;
        }
        let wanted = format!("{stem}しよう{ending}");
        let Some(index) = suggestions.iter().position(|s| s.text == wanted) else {
            return;
        };
        // `suggestions` と `last_candidates` は同じ順に並ぶ
        if let Some(front) = suggestions.get_mut(..=index) {
            front.rotate_right(1);
        }
        if let Some(front) = self.last_candidates.get_mut(..=index) {
            front.rotate_right(1);
        }
        self.volitional = true;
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
