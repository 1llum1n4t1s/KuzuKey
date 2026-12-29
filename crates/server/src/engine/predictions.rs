//! 入力中の予測候補。候補の一覧の先頭に、入力の履歴と辞書の語を足す。
//!
//! 一覧の index が予測の数より小さければ予測、それ以外は予測の数を引いた位置の `last_candidates` を指す。

use super::learning::NotForgotten;
use std::collections::HashSet;

use super::*;
use crate::clauses::learned;

/// 予測に出す数と、そのうち入力の履歴の数
const LIMIT: usize = 5;
const HISTORY_LIMIT: usize = 3;
/// 辞書から引く数（使えない文字の語と重なる語を除くので、多めに引く）
const DICTIONARY_LIMIT: usize = 16;

/// 一覧に出した予測。
pub(super) struct Prediction {
    pub(super) text: String,
    /// 語の全部の読み（ひらがな）
    pub(super) reading: String,
    pub(super) candidate: Candidate,
    /// 入力の履歴から出したか
    pub(super) history: bool,
}

impl Engine {
    /// 打鍵への応答に予測を足す。
    pub(super) fn with_predictions(
        &mut self,
        mut response: proto::ComposingText,
    ) -> proto::ComposingText {
        let typed = self.composing_text.convert_target().to_string();
        let Some(live) = response.suggestions.first().map(|s| s.text.clone()) else {
            return response;
        };
        if !self.client_predictions
            || !self.settings.prediction
            || !self.composing_text.is_at_end_index()
            || !has_kana(&typed)
        {
            return response;
        }

        let length = self.composing_text.input().len();
        let count = ComposingCount::InputCount(isize::try_from(length).unwrap_or(isize::MAX));
        let mut found = Vec::new();
        if self.learning_enabled() {
            let threshold = self.settings.learning_threshold;
            // 打った読みそのもので、通常の候補にもある文は、予測に重ねて出さない
            let whole = typed
                .strip_suffix('n')
                .map_or_else(|| typed.clone(), |head| format!("{head}ん"));
            let shown = &response.suggestions;
            let history = self
                .history
                .matches(&typed, threshold, HISTORY_LIMIT + shown.len())
                .into_iter()
                .filter(|(reading, text)| {
                    *reading != whole || shown.iter().all(|s| s.text != *text)
                })
                .take(HISTORY_LIMIT);
            for (reading, text) in history {
                let candidate = Candidate::new(
                    text,
                    0.0,
                    count.clone(),
                    MIDData::Bos.mid(),
                    Vec::new(),
                    true,
                    true,
                );
                found.push((candidate, Some(reading)));
            }
        }
        let options = self.sentence_options();
        found.extend(
            self.converter
                .request_word_predictions(&self.composing_text, &options, DICTIONARY_LIMIT)
                .into_iter()
                .map(|candidate| (candidate, None)),
        );

        let mut seen = HashSet::from([live]);
        let mut suggestions = Vec::new();
        for (candidate, history) in found {
            if suggestions.len() >= LIMIT {
                break;
            }
            if self.usable(vec![candidate.clone()]).is_empty()
                || !seen.insert(candidate.text.clone())
            {
                continue;
            }
            let from_history = history.is_some();
            let reading = history.unwrap_or_else(|| {
                candidate
                    .data
                    .iter()
                    .map(|element| element.ruby.to_hiragana())
                    .collect()
            });
            suggestions.push(proto::Suggestion {
                text: candidate.text.clone(),
                subtext: String::new(),
                corresponding_count: i32::try_from(length).unwrap_or(i32::MAX),
                learned: from_history || learned(&candidate),
                reading: reading.clone(),
                note: String::new(),
            });
            self.predictions.push(Prediction {
                text: candidate.text.clone(),
                reading,
                candidate,
                history: from_history,
            });
        }
        response.prediction_count = i32::try_from(suggestions.len()).unwrap_or(0);
        suggestions.append(&mut response.suggestions);
        response.suggestions = suggestions;
        response
    }

    /// 1 字の読みの辞書の予測を先に引いて、覚えさせる（最初の打鍵を待たせない）。
    pub fn warm_prediction(&mut self, reading: &str) {
        if !self.settings.prediction {
            return;
        }
        let mut composing_text = ComposingText::default();
        composing_text.insert_str_at_cursor_position(reading, &InputStyle::Direct);
        let options = self.sentence_options();
        let _ = self
            .converter
            .request_word_predictions(&composing_text, &options, 1);
    }

    /// 入力の履歴の 1 件を忘れる。学習の記憶にある同じ文や語も忘れる（残すと、同じ表記がまた予測の先頭に出る）。
    pub(super) fn forget_history(
        &mut self,
        reading: &str,
        text: &str,
    ) -> Result<bool, NotForgotten> {
        // 履歴は打った幅のまま、学習の記憶は半角の数字で残っている
        let word = digits::half(text);
        let katakana = digits::half(&reading.to_katakana());
        let sentence = Candidate::new(
            word.clone(),
            0.0,
            ComposingCount::InputCount(0),
            MIDData::Bos.mid(),
            vec![DicdataElement::new(
                word.clone(),
                katakana.clone(),
                0,
                0,
                0,
                0.0,
                0.0,
                DicdataElementMetadata::EMPTY,
            )],
            false,
            false,
        );
        // 選んだのはこの読みの 1 件なので、読みの違う同じ表記は残す
        let result = self.converter.forget_memory_of_reading(&sentence);
        let done = self.memory_rewritten(result);
        self.stop_composition();
        self.correction = None;
        self.selections.forget(&katakana, &word);
        if !done {
            // 履歴も残し、もう一度忘れられるようにする
            return Err(NotForgotten);
        }
        // 選び直した記録も消す（残すと、読みを最後まで打ったときに、また先頭に出る）
        let chosen = self.choices.forget(reading, &word);
        self.unmark(&sentence.data);
        for prediction in &mut self.predictions {
            prediction.history &= prediction.reading != reading || prediction.text != text;
        }
        Ok(self.history.remove(reading, text) || chosen)
    }
}
