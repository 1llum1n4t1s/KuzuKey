//! 打ち間違いの補正。
//!
//! 読みの途中にアルファベットが残った入力（`correct_letters`）と、全部かなになる入力
//! （`correct_kana`。「arigatoi」→「ありがとい」）を直す。どちらも、打鍵の近くを 1 か所直した
//! 読みを何通りか変換し、辞書の点数がいちばん自然なものを選ぶ。点数は読みが長いほど悪くなるので、
//! 読みの長さで補正して比べる。

use super::*;

/// 打ち間違いの補正で、変換して比べる読みの数の上限。
const CORRECTION_LIMIT: usize = 24;
/// 補正した読みを採る、1 文字あたりの辞書の点数の下限。
const MINIMUM_VALUE_PER_CHARACTER: f32 = -3.5;
/// 全部かなになる打ち間違いで、いちばん点数の悪い語の前後に何打ぶんまで直すか。
const MARGIN: usize = 2;
/// 読み全体を点数だけで変換した結果を、覚えておく読みの数の上限。
const SCORED_LIMIT: usize = 256;
/// 補正した候補を先頭に置いたときの説明。
const NOTE: &str = "打ち間違いの補正";
/// 英字が 2 か所に残るときに、1 か所直した読みのうち、続けて直すものの数の上限。
const PARTIAL_LIMIT: usize = 10;
/// 英字が残る入力で、変換して比べる直した読みの数の上限。
const READING_LIMIT: usize = 24;
/// 英字が 2 か所に残るとき、1 か所直した読み 1 つから続けて直した読みのうち、変換して比べる数の上限。
const PER_PARTIAL_LIMIT: usize = 6;

/// ローマ字をかなにする。
fn kana(keys: &str) -> String {
    let mut composing_text = ComposingText::default();
    composing_text.insert_str_at_cursor_position(keys, &InputStyle::Roman2Kana);
    composing_text.convert_target().to_string()
}

/// 打鍵 `keys` の読み（アルファベットが残ってもよい）。打ちかけが `pending` と同じでなければ None。
fn letters_reading(keys: &str, pending: &str) -> Option<String> {
    let mut kana = kana(keys);
    // 打ち終わりの「n」は「ん」（「すみませn」）
    if pending.is_empty() && kana.ends_with('n') {
        kana.pop();
        kana.push('ん');
    }
    let fixed = typo::body(&kana);
    (kana.strip_prefix(fixed) == Some(pending) && !fixed.is_empty()).then_some(kana)
}

/// 打鍵を 1 つずつ打ったときの、かなの文字数。
fn kana_lengths(keys: &str) -> Vec<usize> {
    let mut composing_text = ComposingText::default();
    keys.chars()
        .map(|key| {
            composing_text.insert_str_at_cursor_position(&key.to_string(), &InputStyle::Roman2Kana);
            composing_text.convert_target().to_string().chars().count()
        })
        .collect()
}

/// 読み（打ちかけを除く）を長さで補正した変換の点数。大きいほど自然。
fn adjusted(candidate: &Candidate, body: &str, tuning: &typo::Tuning) -> f32 {
    candidate.value + tuning.length_bonus * character_count(body) as f32
}

/// 打ったとおりの変換の、読みに収まる語の範囲（読みの文字の位置の、始まりと終わり）。
fn word_ranges(candidate: &Candidate, length: usize) -> Vec<(usize, usize)> {
    let mut at = 0;
    candidate
        .data
        .iter()
        .take(fitting_count(candidate, length))
        .map(|element| {
            let range = (at, at + character_count(&element.ruby));
            at = range.1;
            range
        })
        .collect()
}

/// 点数を比べる範囲。読みの文字 `from..to` にかかる語と、その前後の語を合わせた範囲を返す。
/// 読み全体を変換すると長い文で遅いので、直す場所の近くだけを変換して比べる。
fn region(ranges: &[(usize, usize)], from: usize, to: usize) -> Option<(usize, usize)> {
    let first = ranges.iter().position(|&(_, end)| end > from)?;
    let last = ranges
        .iter()
        .rposition(|&(start, _)| start < to.max(from + 1))?
        .max(first);
    let start = ranges.get(first.saturating_sub(1))?.0;
    let end = ranges.get(last + 1).or(ranges.get(last))?.1;
    Some((start, end))
}

/// 読みの文字（`chars`）の `from..to`。
fn slice(chars: &[char], from: usize, to: usize) -> String {
    chars.get(from..to).unwrap_or_default().iter().collect()
}

/// 読み `typed` を `fixed` に直したとき、`typed` の `start..end` に当たる `fixed` の範囲。
/// 直した場所が `start..end` に収まらなければ None。
fn edit_region(typed: &[char], fixed: &[char], start: usize, end: usize) -> Option<(usize, usize)> {
    let head = typed.iter().zip(fixed).take_while(|(a, b)| a == b).count();
    let tail = typed
        .iter()
        .rev()
        .zip(fixed.iter().rev())
        .take_while(|(a, b)| a == b)
        .count()
        .min(typed.len().saturating_sub(head))
        .min(fixed.len().saturating_sub(head));
    if head < start || typed.len().saturating_sub(tail) > end {
        return None;
    }
    let fixed_end = (end + fixed.len()).checked_sub(typed.len())?;
    (fixed_end >= start && fixed_end <= fixed.len()).then_some((start, fixed_end))
}

/// 直した打鍵、その読み、読みの文字、点数を比べる範囲（読みの文字の位置）。
type Variant = (String, String, Vec<char>, (usize, usize));

#[derive(Clone)]
pub(super) struct Correction {
    pub(super) text: String,
    pub(super) reading: String,
    pub(super) candidate: Candidate,
    /// 全部かなになる打ち間違いを確かな点数の差で直した。先頭に置く
    pub(super) confident: bool,
}

impl Engine {
    /// 打ち間違いを直した候補を足す。打ったとおりの候補にアルファベットが残るとき、または確かな点数の差で
    /// 直せたときは先頭に（説明を添える）、そうでなければ 2 番目に置く。打ったとおりの候補はそのまま残る。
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
        let first = correction.confident
            || suggestions.first().is_none_or(|s| {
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
                note: if first {
                    NOTE.to_string()
                } else {
                    String::new()
                },
            },
        );
        if first {
            self.corrected_reading = Some(correction.reading);
        }
    }

    /// 打ち間違いの疑いがあれば、直した読みのうち、いちばん自然に変換できるものを返す。
    pub(super) fn correct(&mut self, keys: &str, reading: &str) -> Option<Correction> {
        self.typo_trace = typo::Trace::default();
        if typo::is_suspicious(keys, reading) {
            return self.correct_letters(keys, reading);
        }
        self.correct_kana(keys, reading)
    }

    /// 辞書だけで、直前の文の続きとしてではなく変換する設定。
    fn plain_options(&self) -> ConvertRequestOptions {
        let mut options = self.display_options();
        options.zenzai_mode = ZenzaiMode::off();
        // 下の点数の下限は文頭から始まる文のものなので、左の文を使わずに選ぶ
        options.left_words.clear();
        options
    }

    /// 点数だけを見る変換の設定。日付・メールなどの特別な候補と、英字・全角・半角の候補を作らない
    /// （作らない分だけ速い。変換の時間の 2〜5 割）。
    fn scoring_options(&self) -> ConvertRequestOptions {
        let mut options = self.plain_options();
        options.special_candidate_providers = Vec::new();
        options.english_candidate_in_roman2kana_input = false;
        options.full_width_roman_candidate = false;
        options.half_width_kana_candidate = false;
        options
    }

    /// 直した読みを表示するときの設定（ほかの候補と同じ、Zenzai か左の文を使う）。
    fn display_options(&self) -> ConvertRequestOptions {
        let mut options = self.sentence_options();
        options.require_japanese_prediction = PredictionMode::Disabled;
        options.n_best = 1;
        options
    }

    /// 直した読み `kana`（打ちかけを含む）の候補を作る。表示する文字列は、ほかの候補と同じ設定
    /// （Zenzai か左の文）で変換する。
    fn correction_of(
        &mut self,
        kana: String,
        mut candidate: Candidate,
        confident: bool,
        display: bool,
    ) -> Correction {
        let fixed = typo::body(&kana);
        if display {
            let options = self.display_options();
            if self.uses_zenzai() || !options.left_words.is_empty() {
                candidate = self.convert_whole(fixed, &options).unwrap_or(candidate);
            }
        }
        Correction {
            text: construct_candidate_string(&candidate, &characters(fixed)),
            reading: kana,
            candidate,
            confident,
        }
    }

    /// 読みの途中にアルファベットが残る入力を直す。
    ///
    /// 打つたびに探し直す（打つほど文脈が増えて、直し方を選びやすくなるので、前の直し方は使わない）。
    fn correct_letters(&mut self, keys: &str, reading: &str) -> Option<Correction> {
        let tuning = self.typo_tuning;
        let pending = reading
            .strip_prefix(typo::body(reading))
            .unwrap_or_default();
        self.typo_edit = None;

        // 直した (打鍵, 読み)。1 か所で全部直せるものを先に、なければ 2 か所直したもの
        let stuck_letters = typo::stuck_letters(reading);
        let mut partial: Vec<String> = Vec::new();
        let mut readings = self.fixed_readings(keys, pending, stuck_letters, &mut partial);
        if readings.is_empty() {
            for first in partial {
                let mut ignored = Vec::new();
                for found in self
                    .fixed_readings(&first, pending, 0, &mut ignored)
                    .into_iter()
                    .take(PER_PARTIAL_LIMIT)
                {
                    if !readings.iter().any(|(_, kana)| *kana == found.1) {
                        readings.push(found);
                    }
                }
                if readings.len() >= READING_LIMIT {
                    break;
                }
            }
        }
        readings.truncate(READING_LIMIT);
        self.typo_trace.searched = true;
        self.typo_trace.tried = readings.len();

        let mut best: Option<(String, String, Candidate)> = None;
        for (variant, kana) in readings {
            // 打ちかけのアルファベットは含めずに変換する
            let Some(candidate) = self.scored_whole(typo::body(&kana)) else {
                continue;
            };
            if best.as_ref().is_none_or(|(_, other, best)| {
                adjusted(&candidate, typo::body(&kana), &tuning)
                    > adjusted(best, typo::body(other), &tuning)
            }) {
                best = Some((variant, kana, candidate));
            }
        }
        if let Some((variant, kana, candidate)) = &best {
            self.typo_trace.best_keys = Some(variant.clone());
            self.typo_trace.per_character =
                Some(candidate.value / character_count(typo::body(kana)).max(1) as f32);
        }
        // 辞書の点数が読みの長さに比べて低いものは、直せていないとみなす（英単語など）
        let (_, kana, candidate) = best.filter(|(_, kana, candidate)| {
            let length = u16::try_from(character_count(typo::body(kana))).unwrap_or(u16::MAX);
            candidate.value >= MINIMUM_VALUE_PER_CHARACTER * f32::from(length)
        })?;
        Some(self.correction_of(kana, candidate, false, true))
    }

    /// `keys` の、最初にアルファベットが残る打鍵の近くを 1 か所直した読みのうち、アルファベットが
    /// 残らないもの（打鍵と読み）。アルファベットが `stuck_letters` より減ったが残るものは `partial`
    /// に足す（打鍵で）。
    fn fixed_readings(
        &mut self,
        keys: &str,
        pending: &str,
        stuck_letters: usize,
        partial: &mut Vec<String>,
    ) -> Vec<(String, String)> {
        // アルファベットが残ると分かる打鍵まで（バイト数ではなく打鍵の数。全角の打鍵もある）
        let Some(stuck) = keys.char_indices().position(|(start, key)| {
            keys.get(..start + key.len_utf8())
                .is_some_and(|head| typo::is_suspicious(head, &kana(head)))
        }) else {
            return Vec::new();
        };
        let mut readings: Vec<(String, String)> = Vec::new();
        for variant in typo::variants(keys, stuck + 1) {
            let Some(kana) = letters_reading(&variant, pending) else {
                continue;
            };
            if typo::body(&kana).chars().any(|c| c.is_ascii_alphabetic()) {
                if stuck_letters > 0
                    && typo::stuck_letters(&kana) < stuck_letters
                    && typo::is_suspicious(&variant, &kana)
                    && partial.len() < PARTIAL_LIMIT
                    && !partial.contains(&variant)
                {
                    partial.push(variant);
                }
            } else if !readings.iter().any(|(_, other)| *other == kana) {
                readings.push((variant, kana));
                if readings.len() == READING_LIMIT {
                    break;
                }
            }
        }
        readings
    }

    /// 全部かなになる打ち間違い（「arigatoi」→「ありがとい」）を、辞書の点数で見分けて直す。
    ///
    /// 打ったとおりの変換の 1 字あたりの点が悪いときだけ、いちばん点の悪い語の前後の打鍵を 1 か所
    /// 直した読みを変換して比べる。長さで補正した点数が `adopt` 以上よくなる読みを採り、
    /// `adopt_first` 以上なら先頭に置く。採った直し方は、前の打鍵が変わらない間は後の打鍵にも当てる。
    fn correct_kana(&mut self, keys: &str, reading: &str) -> Option<Correction> {
        let body = typo::body(reading);
        let pending = reading.strip_prefix(body).unwrap_or_default();
        if !typo::is_romaji(keys)
            || body.is_empty()
            || body.chars().any(|c| c.is_ascii_alphabetic())
        {
            self.typo_edit = None;
            return None;
        }
        // 打ったとおりの変換（直前に返した先頭の候補）。読みに収まる語だけを使う
        let length = character_count(body);
        let shown = self.last_candidates.first().map(|(_, _, c)| c.clone())?;
        let shown_ranges = word_ranges(&shown, length);
        let typed: Vec<char> = body.chars().collect();
        // 続きを予測している（途中まで打った語）か、自然な変換なら探さない
        self.typo_trace.per_character = Some(shown.value / length as f32);
        let natural = self.typo_tuning.search_below * length as f32;
        let search = shown_ranges.len() == shown.data.len() && shown.value < natural;
        if self.typo_edit.is_none() && !search {
            return None;
        }
        // 直す場所は、比べる点数と同じ、点数だけの変換の区切りで選ぶ。Zenzai の区切りは点数で選んだもの
        // ではないので、直すべき語が細かく分かれたり、末尾（打ちかけとみなして除く語）に隠れたりする
        let started = std::time::Instant::now();
        let mut plain = self.scored_whole(body)?;
        let ranges = word_ranges(&plain, length);

        // 区切りが違っても、見せた変換で覚えた語だった範囲は直さない
        for (element, &(from, to)) in plain.data.iter_mut().zip(&ranges) {
            let learned = shown
                .data
                .iter()
                .zip(&shown_ranges)
                .any(|(word, &(start, end))| {
                    word.metadata.contains(DicdataElementMetadata::IS_LEARNED)
                        && from < end
                        && start < to
                });
            if learned {
                element.metadata.insert(DicdataElementMetadata::IS_LEARNED);
            }
        }

        // 前に採った直し方を、まだ使えるか確かめて当てる
        if let Some(edit) = self.typo_edit.take() {
            if let Some(found) = self.keep_edit(&edit, keys, pending, &typed, &plain, &ranges) {
                self.typo_edit = Some(edit);
                return Some(found);
            }
        }
        if !search {
            return None;
        }
        let mut repeated = false;
        let mut found = self.search_edit(keys, pending, &typed, &plain, &ranges, &mut repeated);
        // 点の悪い語のまわりを前の打鍵で探し終えていたら、見せた変換の区切りでも探す
        if repeated && ranges != shown_ranges {
            found = self.search_edit(keys, pending, &typed, &shown, &shown_ranges, &mut repeated);
        }
        self.typo_trace.micros = started.elapsed().as_micros();
        found
    }

    /// 前に採った直し方 `edit` を `keys` に当てた読みを、点数がまだ十分よければ返す。
    /// 続きを打って、直した場所が覚えた語 (`top`) になったら当てない。
    fn keep_edit(
        &mut self,
        edit: &typo::Edit,
        keys: &str,
        pending: &str,
        typed: &[char],
        top: &Candidate,
        ranges: &[(usize, usize)],
    ) -> Option<Correction> {
        let tuning = self.typo_tuning;
        let fixed_keys = edit.apply(keys)?;
        let kana = self.typed_reading(&fixed_keys, pending)?;
        let fixed: Vec<char> = typo::body(&kana).chars().collect();
        // 直した場所の近くの語。直す前の打鍵のうち、変わった範囲
        let head = edit
            .before
            .chars()
            .zip(edit.after.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let lengths = kana_lengths(keys);
        let from = head
            .checked_sub(1)
            .and_then(|at| lengths.get(at))
            .copied()
            .unwrap_or(0);
        let to = edit
            .before
            .chars()
            .count()
            .checked_sub(1)
            .and_then(|at| lengths.get(at))
            .copied()
            .unwrap_or(0);
        // 打ちかけの子音も 1 字と数える打鍵の位置ではなく、読みどうしの違う範囲で重なりを見る
        let first = typed.iter().zip(&fixed).take_while(|(a, b)| a == b).count();
        let tail = typed
            .iter()
            .rev()
            .zip(fixed.iter().rev())
            .take_while(|(a, b)| a == b)
            .count()
            .min(typed.len().min(fixed.len()) - first);
        // 文字を足すだけの直しでは空の範囲になり、足した場所を中に含む語だけが重なる
        let last = typed.len() - tail;
        let learned = top.data.iter().zip(ranges).any(|(word, &(start, end))| {
            word.metadata.contains(DicdataElementMetadata::IS_LEARNED)
                && first < end
                && start < last
        });
        if learned {
            return None;
        }
        let (start, end) = region(ranges, from.min(to), to)?;
        let delta = self.local_delta(typed, &fixed, start, end)?;
        if delta < tuning.keep {
            return None;
        }
        let whole = self.scored_whole(typo::body(&kana))?;
        let confident = delta >= tuning.adopt_first;
        Some(self.correction_of(kana, whole, confident, confident))
    }

    /// 打鍵の `keys` の、いちばん点の悪い語の前後を 1 か所直して、点数がよくなる読みを探す。
    /// その範囲を前に探し終えていて何もしなかったら、`repeated` を真にする。
    fn search_edit(
        &mut self,
        keys: &str,
        pending: &str,
        typed: &[char],
        top: &Candidate,
        ranges: &[(usize, usize)],
        repeated: &mut bool,
    ) -> Option<Correction> {
        let tuning = self.typo_tuning;
        let started = std::time::Instant::now();
        self.typo_trace.searched = true;
        // いちばん点の悪い語。末尾の語は打ちかけかもしれないので除く（語が 1 つだけなら含める）
        let judged = if ranges.len() > 1 {
            ranges.len() - 1
        } else {
            ranges.len()
        };
        let (_, (from, to)) = top
            .data
            .iter()
            .zip(ranges)
            .take(judged)
            // 覚えた語は直さない
            .filter(|(element, _)| {
                !element
                    .metadata
                    .contains(DicdataElementMetadata::IS_LEARNED)
            })
            .map(|(element, &(from, to))| (element.value() / (to - from).max(1) as f32, (from, to)))
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        let (start, end) = region(ranges, from, to)?;
        // 直す打鍵の範囲
        let lengths = kana_lengths(keys);
        let first = lengths.iter().position(|&length| length > from)?;
        let last = lengths
            .iter()
            .position(|&length| length >= to)
            .unwrap_or_else(|| lengths.len().saturating_sub(1));
        // 同じ範囲を、前に探して採れなかったなら探さない
        let searched = slice(typed, start, end);
        if self.typo_searched.contains(&searched) {
            *repeated = true;
            return None;
        }
        // 直す打鍵は、その語の打鍵に近いものから（上限や時間で、遠いものが落ちるように）
        let mut variants = typo::nn_vowel(keys);
        for ring in 0..=MARGIN {
            for variant in typo::interleave(typo::variant_kinds(
                keys,
                first.saturating_sub(ring),
                last.saturating_add(1 + ring).min(lengths.len()),
            )) {
                if !variants.contains(&variant) {
                    variants.push(variant);
                }
            }
        }

        let base = self.local_score(typed, start, end, true)?;
        // 直した読みのうち、直した語の読みが辞書にある語のものを先に変換する（変換は 1 つ数 ms なので、
        // 上限までに、見込みのあるものを試し終える）
        let mut seen: Vec<String> = vec![format!("{}{pending}", typed.iter().collect::<String>())];
        let mut known: Vec<Variant> = Vec::new();
        let mut unknown: Vec<Variant> = Vec::new();
        for variant in variants {
            let Some(kana) = self.typed_reading(&variant, pending) else {
                continue;
            };
            if seen.contains(&kana) {
                continue;
            }
            seen.push(kana.clone());
            let fixed: Vec<char> = typo::body(&kana).chars().collect();
            let Some(region) = edit_region(typed, &fixed, start, end) else {
                continue;
            };
            // 直した語（その前後の語を含めた範囲も）の読みが辞書にあるか
            let mut is_word = false;
            for (word_start, word_end) in [edit_region(typed, &fixed, from, to), Some(region)]
                .into_iter()
                .flatten()
            {
                let word = slice(&fixed, word_start, word_end);
                if !word.is_empty()
                    && !self
                        .converter
                        .standard_words(&word.to_katakana())
                        .is_empty()
                {
                    is_word = true;
                    break;
                }
            }
            let list = if is_word { &mut known } else { &mut unknown };
            list.push((variant, kana, fixed, region));
        }
        let mut best: Option<(f32, String, String)> = None;
        for (variant, kana, fixed, (variant_start, variant_end)) in known.into_iter().chain(unknown)
        {
            if self.typo_trace.tried == CORRECTION_LIMIT
                || (tuning.budget_ms > 0
                    && started.elapsed().as_millis() >= u128::from(tuning.budget_ms))
            {
                break;
            }
            self.typo_trace.tried += 1;
            let Some(score) = self.local_score(&fixed, variant_start, variant_end, false) else {
                continue;
            };
            if best.as_ref().is_none_or(|(other, _, _)| score > *other) {
                best = Some((score, variant, kana));
            }
        }
        let Some((score, variant, kana)) = best else {
            self.typo_searched.push(searched);
            return None;
        };
        let delta = score - base;
        self.typo_trace.best_delta = Some(delta);
        self.typo_trace.best_keys = Some(variant.clone());
        if delta < tuning.adopt {
            self.typo_searched.push(searched);
            return None;
        }
        self.typo_edit = Some(typo::Edit::between(keys, &variant));
        let whole = self.scored_whole(typo::body(&kana))?;
        let confident = delta >= tuning.adopt_first;
        Some(self.correction_of(kana, whole, confident, confident))
    }

    /// 読み `typed` の `start..end` を変換した点数（長さで補正する）。`learned` なら学習した語も使う。
    ///
    /// 直した読みの点数には学習を使わない。学習の加点は点数の差の閾値より大きく、よく使う語
    /// （「フォト」）があると、正しく打った読み（「ごとに」）まで直してしまうため。打ったとおりの読みの
    /// 点数には使う（覚えた語は直さない）。
    fn local_score(
        &mut self,
        chars: &[char],
        start: usize,
        end: usize,
        learned: bool,
    ) -> Option<f32> {
        let tuning = self.typo_tuning;
        let text = slice(chars, start, end);
        let mut options = self.scoring_options();
        options.ignore_learning_memory = !learned;
        // 点数は、文字セットなどで候補を落とす前のもので比べる（落とした後の読みどおりのカタカナなどが
        // 直した読みの点数を押し上げて、直さなくてよいものを直さないため）
        let candidate = self
            .convert_apart_raw(&text, &options)
            .into_iter()
            .find(|candidate| reads_as(candidate, &text))?;
        Some(adjusted(&candidate, &text, &tuning))
    }

    /// 直す前の読み `typed` と直した読み `fixed` の、`start..end`（直す前の位置）の点数の差。
    fn local_delta(
        &mut self,
        typed: &[char],
        fixed: &[char],
        start: usize,
        end: usize,
    ) -> Option<f32> {
        let (fixed_start, fixed_end) = edit_region(typed, fixed, start, end)?;
        let before = self.local_score(typed, start, end, true)?;
        let after = self.local_score(fixed, fixed_start, fixed_end, false)?;
        Some(after - before)
    }

    /// 打鍵 `keys` の読み。打ちかけが `pending` で、読みの残りにアルファベットがなければ Some。
    fn typed_reading(&self, keys: &str, pending: &str) -> Option<String> {
        let kana = kana(keys);
        let fixed = typo::body(&kana);
        (kana.strip_prefix(fixed) == Some(pending)
            && !fixed.is_empty()
            && !fixed.chars().any(|c| c.is_ascii_alphabetic()))
        .then_some(kana)
    }

    /// 読み `reading` 全体を、点数だけで（`plain_options`）変換した候補。
    ///
    /// 打つたびに、直した読みを全文から変換し直すと、入力が長いほど遅い。結果は読みだけで決まり、
    /// 子音だけを打つ間は読みが変わらないので、読みごとに覚える（辞書・学習・設定が変わるまで）。
    fn scored_whole(&mut self, reading: &str) -> Option<Candidate> {
        if let Some(found) = self.scored_readings.get(reading) {
            return found.clone();
        }
        let plain = self.plain_options();
        let found = self.convert_whole(reading, &plain);
        if self.scored_readings.len() >= SCORED_LIMIT {
            self.scored_readings.clear();
        }
        self.scored_readings
            .insert(reading.to_string(), found.clone());
        found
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

    /// 直前の打ち間違いの補正の探索の記録（計測用）。
    pub fn typo_trace(&self) -> typo::Trace {
        self.typo_trace.clone()
    }

    /// 打ち間違いの補正の点数の設定を替える（計測用）。
    pub fn set_typo_tuning(&mut self, tuning: typo::Tuning) {
        self.typo_tuning = tuning;
        self.correction = None;
        self.typo_edit = None;
        self.typo_searched.clear();
        self.scored_readings.clear();
    }
}
