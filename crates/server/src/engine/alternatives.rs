//! 読み全体の、ほかの区切り方・表記の候補。
//!
//! Zenzai は先頭の字から順に表記を決めるので、決まった表記に合わない区切り（「統括良すぎて」に対する
//! 「透過強すぎて」）の文が候補から消える。辞書だけで変換した上位の文を足して、選べるようにする。

use kana_kanji_converter::converter_api::RequestQuery;

use super::*;

impl Engine {
    /// 辞書だけで変換した上位の文（`n_best` 件まで）を、エンジンが返した文の候補のすぐ後ろに足す。
    /// 同じ文が後ろにあれば、足す代わりに前へ動かす。先頭を変えるのは `dictionary_words.rs` だけ。
    pub(super) fn add_alternatives(
        &mut self,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        // 打ちかけのローマ字が残る間は、文がまだ決まらない
        if suggestions.is_empty() {
            return;
        }
        let body = typo::body(reading);
        if body != reading {
            // 子音を打つたびに、辞書の語が分かれた表記に戻らないようにする
            if let Some(dictionary) = self.dictionary_top.clone() {
                if reads_as(&dictionary, body) {
                    self.keep_dictionary_words(reading, &dictionary, suggestions);
                }
            }
            return;
        }
        let mut options = self.sentence_options();
        options.require_japanese_prediction = PredictionMode::Disabled;
        options.request_query = RequestQuery::PerfectMatch;
        options.zenzai_mode = ZenzaiMode::off();
        let limit = options.n_best;

        // 入力中の変換とは別のセッションを使い続けて、前の打鍵の計算を使い回す
        let session = match self.alternatives_session.take() {
            Some(session) => session,
            None => self.converter.create_session(),
        };
        let composing_text = &self.composing_text;
        let found = self.converter.with_session(&session, |converter| {
            converter
                .request_candidates(composing_text, &options)
                .main_results
        });
        self.alternatives_session = Some(session);

        self.dictionary_top = found
            .iter()
            .find_map(|found| found.first())
            .filter(|candidate| reads_as(candidate, reading))
            .cloned();

        let mut at = leading_sentences(reading, suggestions).min(self.last_candidates.len());
        let wire = i32::try_from(self.composing_text.input().len()).unwrap_or(i32::MAX);
        let reading_characters = characters(reading);
        for candidate in self
            .usable(found.unwrap_or_default())
            .into_iter()
            .filter(|candidate| reads_as(candidate, reading))
            .take(limit)
        {
            let text = construct_candidate_string(&candidate, &reading_characters);
            if let Some(existing) = suggestions.iter().position(|s| s.text == text) {
                // 読みより先まで続く予測は、足りない分をかなで表示するので同じ文になることがある。そのまま
                // 確定すると前半の語しか覚えず、選び直しても次の先頭が変わらないので、読み全体の変換に替える
                if let Some(last) = self
                    .last_candidates
                    .get_mut(existing)
                    .filter(|(_, _, last)| !reads_as(last, reading))
                {
                    let shown = &mut suggestions[existing];
                    shown.subtext.clear();
                    shown.corresponding_count = wire;
                    shown.learned = learned(&candidate);
                    shown.reading = reading.to_string();
                    *last = (text.clone(), wire, candidate);
                }
                // 後ろのほうにある同じ文（かなだけの候補を除く）は、ここへ動かす
                if existing > at && !is_kana(&text, reading) {
                    let suggestion = suggestions.remove(existing);
                    let last = self.last_candidates.remove(existing);
                    suggestions.insert(at, suggestion);
                    self.last_candidates.insert(at, last);
                    at += 1;
                }
                continue;
            }
            suggestions.insert(
                at,
                proto::Suggestion {
                    text: text.clone(),
                    subtext: String::new(),
                    corresponding_count: wire,
                    learned: learned(&candidate),
                    reading: reading.to_string(),
                    note: String::new(),
                },
            );
            self.last_candidates.insert(at, (text, wire, candidate));
            at += 1;
        }
        if let Some(dictionary) = self.dictionary_top.clone() {
            self.keep_dictionary_words(reading, &dictionary, suggestions);
        }
    }

    /// 先頭が文の一部だけの候補なら、読み全体の最初の文を先頭へ動かす。
    pub(super) fn lead_with_a_sentence(
        &mut self,
        reading: &str,
        suggestions: &mut Vec<proto::Suggestion>,
    ) {
        let at = suggestions
            .iter()
            .position(|s| s.subtext.is_empty() && !is_kana(&s.text, reading))
            .filter(|&at| at > 0 && at < self.last_candidates.len());
        if let Some(at) = at {
            let suggestion = suggestions.remove(at);
            suggestions.insert(0, suggestion);
            let last = self.last_candidates.remove(at);
            self.last_candidates.insert(0, last);
        }
    }

    /// 前の変換の計算を捨てる。学習や辞書が変わったときに呼ぶ。
    pub(super) fn stop_composition(&mut self) {
        self.converter.stop_composition();
        self.forget_alternatives();
    }

    /// ほかの区切り方の候補の、前の変換の計算を捨てる。
    pub(super) fn forget_alternatives(&mut self) {
        if let Some(session) = self.alternatives_session.take() {
            self.converter.remove_session(&session);
        }
    }
}

/// 先頭から続く、読み全体を変換した候補の数。2 番目以降の、かなのままの候補の手前で止める。
fn leading_sentences(reading: &str, suggestions: &[proto::Suggestion]) -> usize {
    suggestions
        .iter()
        .enumerate()
        .take_while(|(index, s)| {
            *index == 0 || (s.subtext.is_empty() && !is_kana(&s.text, reading))
        })
        .count()
}
