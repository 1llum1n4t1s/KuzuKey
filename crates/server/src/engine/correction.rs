//! 打ち間違いの補正。

use super::*;

/// 打ち間違いの補正で、変換して比べる読みの数の上限。
const CORRECTION_LIMIT: usize = 24;
/// 補正した読みを採る、1 文字あたりの辞書の点数の下限。
const MINIMUM_VALUE_PER_CHARACTER: f32 = -3.5;

/// ローマ字をかなにする。
fn kana(keys: &str) -> String {
    let mut composing_text = ComposingText::default();
    composing_text.insert_str_at_cursor_position(keys, &InputStyle::Roman2Kana);
    composing_text.convert_target().to_string()
}

#[derive(Clone)]
pub(super) struct Correction {
    pub(super) text: String,
    pub(super) reading: String,
    pub(super) candidate: Candidate,
}

impl Engine {
    /// 打ち間違いを直した候補を足す。打ったとおりの候補にアルファベットが残るときは先頭に、
    /// そうでなければ 2 番目に置く。打ったとおりの候補はそのまま残る。
    pub(super) fn add_correction(
        &mut self,
        keys: &str,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        if self
            .correction
            .as_ref()
            .is_none_or(|(seen, _)| seen != keys)
        {
            let found = self.correct(keys, reading);
            self.correction = Some((keys.to_string(), found));
        }
        let Some(correction) = self
            .correction
            .as_ref()
            .and_then(|(_, found)| found.clone())
        else {
            return;
        };
        if suggestions.iter().any(|s| s.text == correction.text) {
            return;
        }
        let first = suggestions.first().is_none_or(|s| {
            let shown = format!("{}{}", s.text, s.subtext);
            typo::body(&shown).chars().any(|c| c.is_ascii_lowercase())
        });
        let at = usize::from(!first).min(suggestions.len());
        // 打ちかけのローマ字は、候補に含めず残りとして扱う
        let pending = reading
            .strip_prefix(typo::body(reading))
            .unwrap_or_default();
        let length = self
            .composing_text
            .input()
            .len()
            .saturating_sub(pending.len());
        let wire = i32::try_from(length).unwrap_or(i32::MAX);
        let mut candidate = correction.candidate;
        let learned = learned(&candidate);
        candidate.composing_count =
            ComposingCount::InputCount(isize::try_from(length).unwrap_or(isize::MAX));
        self.last_candidates.insert(
            at.min(self.last_candidates.len()),
            (correction.text.clone(), wire, candidate),
        );
        suggestions.insert(
            at,
            proto::Suggestion {
                text: correction.text,
                subtext: pending.to_string(),
                corresponding_count: wire,
                learned,
                reading: correction.reading.clone(),
                note: String::new(),
            },
        );
        if first {
            self.corrected_reading = Some(correction.reading);
        }
    }

    /// 打ち間違いの疑いがあれば、直した読みのうち、いちばん自然に変換できるものを返す。
    pub(super) fn correct(&mut self, keys: &str, reading: &str) -> Option<Correction> {
        if !typo::is_suspicious(keys, reading) {
            return None;
        }
        // アルファベットが残ると分かる打鍵まで（バイト数ではなく打鍵の数。全角の打鍵もある）
        let stuck = keys.char_indices().position(|(start, key)| {
            keys.get(..start + key.len_utf8())
                .is_some_and(|head| typo::is_suspicious(head, &kana(head)))
        })? + 1;
        let pending = reading
            .strip_prefix(typo::body(reading))
            .unwrap_or_default();
        let mut readings: Vec<String> = Vec::new();
        for variant in typo::variants(keys, stuck) {
            let mut kana = kana(&variant);
            // 打ち終わりの「n」は「ん」（「すみませn」）
            if pending.is_empty() && kana.ends_with('n') {
                kana.pop();
                kana.push('ん');
            }
            let fixed = typo::body(&kana);
            if kana.strip_prefix(fixed) == Some(pending)
                && !fixed.is_empty()
                && !fixed.chars().any(|c| c.is_ascii_alphabetic())
                && !readings.contains(&kana)
            {
                readings.push(kana);
                if readings.len() == CORRECTION_LIMIT {
                    break;
                }
            }
        }

        let mut options = self.sentence_options();
        options.require_japanese_prediction = PredictionMode::Disabled;
        options.n_best = 1;
        // 下の点数の下限は文頭から始まる文のものなので、左の文を使わずに選ぶ
        let mut plain = options.clone();
        plain.zenzai_mode = ZenzaiMode::off();
        plain.left_words.clear();
        let mut best: Option<(String, Candidate)> = None;
        for kana in readings {
            // 打ちかけのアルファベットは含めずに変換する
            let Some(candidate) = self.convert_whole(typo::body(&kana), &plain) else {
                continue;
            };
            if best
                .as_ref()
                .is_none_or(|(_, other)| candidate.value > other.value)
            {
                best = Some((kana, candidate));
            }
        }
        // 辞書の点数が読みの長さに比べて低いものは、直せていないとみなす（英単語など）
        let (kana, mut candidate) = best.filter(|(kana, candidate)| {
            let length = u16::try_from(characters(typo::body(kana)).len()).unwrap_or(u16::MAX);
            candidate.value >= MINIMUM_VALUE_PER_CHARACTER * f32::from(length)
        })?;
        // 表示する文字列は、ほかの候補と同じ設定（Zenzai か左の文）で変換する
        let fixed = typo::body(&kana);
        if self.uses_zenzai() || !options.left_words.is_empty() {
            candidate = self.convert_whole(fixed, &options).unwrap_or(candidate);
        }
        Some(Correction {
            text: construct_candidate_string(&candidate, fixed),
            reading: kana,
            candidate,
        })
    }

    /// `reading` を別のセッションで変換し、全体を読む候補を返す。
    pub(super) fn convert_whole(
        &mut self,
        reading: &str,
        options: &ConvertRequestOptions,
    ) -> Option<Candidate> {
        self.convert_apart(reading, options)
            .into_iter()
            .find(|candidate| reads_as(candidate, reading))
    }
}
