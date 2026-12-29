//! 文節の編集。

use super::*;

impl Engine {
    /// 文節変換の開始と操作。文節の状態が無いときの操作は、空の応答を返す。
    pub fn edit_clauses(&mut self, action: Action, value: i32) -> proto::EditClausesResponse {
        match action {
            Action::Start => {
                self.drop_clauses();
                self.clauses = self.start_clauses(value != 0);
            }
            Action::Cancel => {
                self.drop_clauses();
                return proto::EditClausesResponse {
                    composing_text: Some(self.convert()),
                    ..Default::default()
                };
            }
            Action::Focus
            | Action::Resize
            | Action::Select
            | Action::SetText
            | Action::CommitFirst
            | Action::Decide
            | Action::DeleteChar
            | Action::DeleteClause
            | Action::Insert => {}
        }
        let Some(mut clauses) = self.clauses.take() else {
            return proto::EditClausesResponse::default();
        };

        let offset = isize::try_from(value).unwrap_or(0);
        let mut committed = 0;
        match action {
            Action::Focus => clauses.focus = moved_focus(&clauses, offset),
            Action::CommitFirst => {
                self.commit_first_clause(&mut clauses, &mut Vec::new());
                settle_focus(&mut clauses);
            }
            Action::Decide => committed = self.decide_clause(&mut clauses),
            Action::Resize => self.resize_clause(&mut clauses, offset),
            Action::Select => {
                if let Some(unit) = clauses.units.get_mut(clauses.focus) {
                    unit.selected = usize::try_from(value)
                        .unwrap_or(0)
                        .min(unit.choices.len().saturating_sub(1));
                }
            }
            Action::DeleteChar => {
                self.end_origin(&mut clauses);
                self.delete_clause_char(&mut clauses);
            }
            Action::DeleteClause => {
                self.end_origin(&mut clauses);
                self.delete_clause(&mut clauses);
            }
            Action::Start | Action::Cancel | Action::SetText | Action::Insert => {}
        }

        // 全部消したときは、文節の状態を残さない。空の `composing_text` を付けて、
        // 状態が無いときの空の応答と区別する
        if clauses.units.is_empty() {
            return proto::EditClausesResponse {
                composing_text: Some(proto::ComposingText::default()),
                ..Default::default()
            };
        }
        let mut response = self.clause_response(clauses);
        response.committed = i32::try_from(committed).unwrap_or(i32::MAX);
        response
    }

    /// 注目文節を決定済みにして次の未決定へ移り、先頭から続く決定済みを確定する。返すのは確定した数。
    fn decide_clause(&mut self, clauses: &mut ClauseConversion) -> usize {
        let Some(unit) = clauses.units.get_mut(clauses.focus) else {
            return 0;
        };
        unit.decided = true;
        clauses.focus = moved_focus(clauses, 1);
        // 1 回のキーで確定する文節の間では、同じ語は 1 度だけ数える
        let mut counted = Vec::new();
        let mut committed = 0;
        while clauses.units.len() >= 2 && clauses.units.first().is_some_and(|unit| unit.decided) {
            let (count, focus) = (clauses.units.len(), clauses.focus);
            self.commit_first_clause(clauses, &mut counted);
            // 確定を断られた
            if clauses.units.len() == count {
                break;
            }
            clauses.focus = focus.saturating_sub(1);
            committed += 1;
        }
        committed
    }

    /// 注目文節の表示の末尾の 1 字を消す。読みの末尾と同じ字なら、読みからも消す。
    pub(super) fn delete_clause_char(&mut self, clauses: &mut ClauseConversion) {
        let Some(unit) = clauses.units.get_mut(clauses.focus) else {
            return;
        };
        let mut text = characters(unit.chosen().map_or(&unit.reading, |choice| &choice.text));
        let removed = text.pop();
        if text.is_empty() {
            self.delete_clause(clauses);
            return;
        }
        let text: String = text.iter().map(ToString::to_string).collect();
        let mut reading = characters(&unit.reading);
        // 読みは 1 字残す（候補を並べ直せるように）
        // 表示の数字は打った幅（全角）で、読みの数字は半角
        let trimmed = reading.len() > 1
            && reading.last().map(|c| digits::half(c.as_str()))
                == removed.map(|c| digits::half(c.as_str()));
        let focus = clauses.focus;
        let end = reading_end(clauses, focus);
        let before = readings(clauses);
        if let Some(unit) = clauses.units.get_mut(focus) {
            if trimmed {
                reading.pop();
                unit.reading = reading.iter().map(ToString::to_string).collect();
            }
            self.rechoose(unit, &text);
        }
        if trimmed {
            self.delete_reading(clauses, &before, end, 1);
        }
    }

    /// 注目文節の末尾に `text` を打ち足す（Microsoft IME の Esc・Backspace の後の入力）。
    /// 後ろの文節は変換したまま残す。文節の状態が無ければ空の応答。
    pub fn insert_into_clause(&mut self, text: &str) -> proto::EditClausesResponse {
        let Some(mut clauses) = self.clauses.take() else {
            return proto::EditClausesResponse::default();
        };
        self.end_origin(&mut clauses);
        let focus = clauses.focus;
        let Some((mut shown, old)) = clauses.units.get(focus).map(|unit| {
            let shown = unit.chosen().map_or(&unit.reading, |choice| &choice.text);
            (characters(shown), characters(&unit.reading))
        }) else {
            self.clauses = Some(clauses);
            return proto::EditClausesResponse::default();
        };
        let end = reading_end(&clauses, focus);
        let readings = readings(&clauses);
        let total = character_count(&readings);
        // 打ち間違いを直した読みで区切ったときは、直した読みに置き換える
        if self.composing_text.convert_target() != readings {
            self.composing_text =
                Widths::of(self.composing_text.input(), self.settings.half_numbers)
                    .rebuild(&readings);
        }
        let after = isize::try_from(total.saturating_sub(end)).unwrap_or(0);
        self.composing_text
            .move_cursor_from_cursor_position(isize::MAX);
        self.composing_text.move_cursor_from_cursor_position(-after);
        self.insert_typed(text);
        self.composing_text
            .move_cursor_from_cursor_position(isize::MAX);
        self.discard_candidates();

        let target = characters(self.composing_text.convert_target());
        let new_end = (end + target.len()).saturating_sub(total);
        let start = end.saturating_sub(old.len());
        let new = target.get(start..new_end).unwrap_or_default();
        // ローマ字がかなになると、末尾の字が置き換わる
        let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        shown.truncate(shown.len().saturating_sub(old.len() - same));
        shown.extend(new.iter().skip(same).cloned());
        if let Some(unit) = clauses.units.get_mut(focus) {
            unit.reading = new.iter().map(ToString::to_string).collect();
            let shown: String = shown.iter().map(ToString::to_string).collect();
            self.rechoose(unit, &shown);
        }
        self.clause_response(clauses)
    }

    /// 注目文節を、読みごと消す。
    pub(super) fn delete_clause(&mut self, clauses: &mut ClauseConversion) {
        if clauses.focus >= clauses.units.len() {
            return;
        }
        let end = reading_end(clauses, clauses.focus);
        let before = readings(clauses);
        let removed = clauses.units.remove(clauses.focus);
        clauses.focus = clauses.focus.min(clauses.units.len().saturating_sub(1));
        settle_focus(clauses);
        self.delete_reading(clauses, &before, end, character_count(&removed.reading));
    }

    /// 変換対象の、`end` 字目までの `count` 字を消す。`before` は消す前の読み全体、
    /// `clauses` は消した後の文節。
    pub(super) fn delete_reading(
        &mut self,
        clauses: &ClauseConversion,
        before: &str,
        end: usize,
        count: usize,
    ) {
        let total = character_count(before);
        if self.composing_text.convert_target() == before && end <= total {
            let after = isize::try_from(total - end).unwrap_or(0);
            self.composing_text.move_cursor_from_cursor_position(-after);
            self.composing_text
                .delete_backward_from_cursor_position(isize::try_from(count).unwrap_or(0));
            self.composing_text.move_cursor_from_cursor_position(after);
        } else {
            // 打ち間違いを直した読みで区切ったときは、直した読みに置き換える
            let mut widths = Widths::of(self.composing_text.input(), self.settings.half_numbers);
            let characters = characters(before);
            let digits_in = |from: usize, to: usize| -> usize {
                characters
                    .iter()
                    .take(to)
                    .skip(from)
                    .map(|c| digits::count(c.as_str()))
                    .sum()
            };
            let start = end.saturating_sub(count);
            widths.remove(digits_in(0, start), digits_in(start, end));
            self.composing_text = widths.rebuild(&readings(clauses));
        }
        self.discard_candidates();
    }

    /// 注目文節の文字列を `text` にする（F6〜F10・無変換）。文節の状態が無ければ空の応答。
    pub fn set_clause_text(&mut self, text: &str) -> proto::EditClausesResponse {
        let Some(mut clauses) = self.clauses.take() else {
            return proto::EditClausesResponse::default();
        };
        // 表示の先頭か末尾の 1 字だけにする操作（ATOK の PageDown・PageUp）は、変換の訂正ではない
        let shortened = clauses
            .units
            .get(clauses.focus)
            .and_then(Unit::chosen)
            .is_some_and(|choice| {
                let shown = characters(&choice.text);
                shown.len() > 1
                    && [shown.first(), shown.last()]
                        .into_iter()
                        .flatten()
                        .any(|c| c.as_str() == text)
            });
        if shortened {
            self.end_origin(&mut clauses);
        }
        if let Some(unit) = clauses.units.get_mut(clauses.focus) {
            self.choose_text(unit, text, true);
        }
        self.clause_response(clauses)
    }

    /// 文節の候補を並べたうえで、`text` を選ぶ（無ければ候補の末尾に足す）。
    pub(super) fn choose_text(&mut self, unit: &mut Unit, text: &str, literal: bool) {
        self.list_choices(unit);
        unit.push(Choice {
            text: text.to_string(),
            candidate: None,
            literal,
            note: "",
        });
        if let Some(index) = unit
            .choices
            .iter()
            .position(|c| c.text == text && c.literal == literal)
        {
            unit.selected = index;
        }
    }

    /// 読みを書き換えた文節の候補を作り直して、`text` を選ぶ。0 番目は読みの変換のままなので、
    /// 続けて Space を押せば変換できる。
    pub(super) fn rechoose(&mut self, unit: &mut Unit, text: &str) {
        unit.choices.clear();
        unit.selected = 0;
        unit.listed = false;
        self.choose_text(unit, text, false);
    }

    pub(super) fn clause_response(
        &mut self,
        mut clauses: ClauseConversion,
    ) -> proto::EditClausesResponse {
        let widths = Widths::of(self.composing_text.input(), self.settings.half_numbers);
        let skip = clauses
            .units
            .iter()
            .take(clauses.focus)
            .map(|unit| digits::count(&unit.reading))
            .sum();
        let keys = self.clause_keys(&clauses);
        if let Some(unit) = clauses.units.get_mut(clauses.focus) {
            self.list_choices(unit);
            unit.settle_widths(&widths, skip);
            // 打った文字が読みそのもの（再変換・読みから作り直した入力）なら、英字の打鍵は無い
            let typed = keys
                .get(clauses.focus)
                .filter(|keys| !keys.is_empty() && **keys != unit.reading);
            if let Some(keys) = typed.filter(|_| self.settings.romaji && has_kana(&unit.reading)) {
                let text = romaji(keys);
                if unit.choices.iter().all(|choice| choice.text != text) {
                    unit.push(Choice {
                        text,
                        candidate: None,
                        literal: true,
                        note: "",
                    });
                }
            }
        }
        let mut response = clauses.response(&widths);
        for (clause, keys) in response.clauses.iter_mut().zip(keys) {
            clause.input = if keys.is_empty() {
                clause.reading.clone()
            } else {
                keys
            };
        }
        self.clauses = Some(clauses);
        response
    }

    /// 各文節の打った文字。打った文字を、文節の読みの長さで順に切り分ける。
    fn clause_keys(&self, clauses: &ClauseConversion) -> Vec<String> {
        let input = self.composing_text.input();
        let (mut start, mut surface) = (0, 0);
        let count = clauses.units.len();
        // 打鍵の先頭から n 個の読みの文字数。文節ごとに作り直さないように、まとめて数える
        let lengths: Vec<usize> = if count < 2 {
            Vec::new()
        } else {
            (0..=input.len())
                .map(|end| {
                    let target = ComposingText::get_convert_target(input.iter().take(end));
                    character_count(&target)
                })
                .collect()
        };
        let mut keys = Vec::with_capacity(count);
        for (index, unit) in clauses.units.iter().enumerate() {
            surface += character_count(&unit.reading);
            let end = if index + 1 == count {
                input.len()
            } else {
                // `input_boundary` と同じ境目
                let found = lengths.iter().rposition(|&length| length <= surface);
                found.unwrap_or(0).max(start)
            };
            keys.push(input.get(start..end).map(typed_keys).unwrap_or_default());
            start = end;
        }
        keys
    }

    /// 先頭の文節を学習して取り除く。文節が 1 つのときは何もしない（client が全体を確定する）。
    /// `counted` は今回の確定で数えた語（`memorize`）。
    pub(super) fn commit_first_clause(
        &mut self,
        clauses: &mut ClauseConversion,
        counted: &mut Vec<(String, String, bool)>,
    ) {
        if clauses.units.len() < 2 {
            return;
        }
        let Some(first) = clauses.units.first() else {
            return;
        };
        // 打ち間違いを直した読みで区切ったときは、打った文字と対応しないので確定しない
        if !self
            .composing_text
            .convert_target()
            .starts_with(&first.reading)
        {
            return;
        }
        let length = character_count(&first.reading);
        let text = first.chosen().map_or(&first.reading, |choice| &choice.text);
        let before = self.word_before();
        let after = clauses.units.get(1).map(Unit::words);
        let after = after.as_ref().and_then(|words| words.first());
        let words = first.words();
        let stray = digits::strays(before, &words, after).contains(&true);
        self.commits_forgotten = self.was_forgotten(text);
        self.extend_left(text, words);
        self.push_unit(&first.reading, text);
        if let Some(origin) = &mut clauses.origin {
            origin.committed_reading.push_str(&first.reading);
            origin.committed_text.push_str(text);
            origin.dated |= dates::is_date(&first.reading, text);
        }
        if stray || !first.is_candidate() {
            self.unit.invalidate();
        }
        if let Some(candidate) = first.chosen().and_then(|choice| choice.candidate.as_ref()) {
            if self.learning_enabled() {
                self.stop_composition();
                self.commits_forgotten = self.was_forgotten_within(text);
                self.memorize(candidate, before, after, counted);
            }
        }
        self.commits_forgotten = false;
        self.composing_text
            .prefix_complete(&completed_count(&self.composing_text, length));
        self.discard_candidates();
        clauses.units.remove(0);
        clauses.focus = 0;
    }

    /// 入力全体を文節に分ける。読みが空なら None。
    /// `keep_shown`（ライブ変換）では、いま表示している先頭の候補で区切り、表示を変えない。
    pub(super) fn start_clauses(&mut self, keep_shown: bool) -> Option<ClauseConversion> {
        // 打ち間違いを直した候補を先頭に出しているときは、直した読みで区切る
        let corrected = self
            .corrected_reading
            .clone()
            .filter(|_| self.composing_text.is_at_end_index());
        // カーソルが途中の間は、変換した候補を表示していない。「しよう」に並べ直した候補も、区切りに使う
        let shown = ((keep_shown || corrected.is_some() || self.reordered)
            && self.composing_text.is_at_end_index())
        .then(|| self.last_candidates.first())
        .flatten()
        .cloned();
        let typed = i32::try_from(self.composing_text.input().len()).unwrap_or(i32::MAX);
        // 校正支援が足した候補は語を持たないので、区切れない。記憶だけの先頭を外すと先頭に来る。
        // 打った全体の候補なら表示のまま 1 文節にし、そうでなければ変換し直す
        let wordless = shown
            .as_ref()
            .filter(|(_, wire, candidate)| candidate.data.is_empty() && *wire >= typed)
            .map(|(text, _, _)| text.clone());
        let shown = shown
            .map(|(_, _, candidate)| candidate)
            .filter(|candidate| !candidate.data.is_empty());
        self.composing_text
            .move_cursor_from_cursor_position(isize::MAX);
        let reading = corrected.unwrap_or_else(|| self.composing_text.convert_target().to_string());
        if reading.is_empty() {
            return None;
        }
        let length = character_count(&reading);
        // 表示は、候補の語のうち読みに収まるものと、残りのかな（`construct_candidate_string`）
        let shown = shown.map(|mut candidate| {
            candidate.data.truncate(fitting_count(&candidate, length));
            candidate
        });
        let complete = shown
            .clone()
            .filter(|candidate| reads_as(candidate, &reading));
        let found = complete.or_else(|| {
            let single = std::mem::replace(&mut self.zenzai_inference_limit, WHOLE_INFERENCE_LIMIT);
            let options = self.sentence_options();
            self.zenzai_inference_limit = single;
            // 予測候補を避けて、読みの全体と一致する候補で区切る
            let candidates = self
                .converter
                .request_candidates(&self.composing_text, &options)
                .main_results;
            self.usable(candidates)
                .into_iter()
                .find(|candidate| reads_as(candidate, &reading))
                .map(|candidate| {
                    // 辞書だけの変換が同じ読みのものでなければ、比べられない
                    let comparable = self
                        .dictionary_top
                        .as_ref()
                        .is_some_and(|top| reads_as(top, &reading));
                    comparable
                        .then(|| self.in_dictionary_spelling(&candidate))
                        .flatten()
                        .unwrap_or(candidate)
                })
        });
        let whole = reading.clone();
        let reading = characters(&reading);
        let mut units = self.divide_reading(&reading, found.as_ref(), &self.left_words());
        // 学習の記憶を使わない区切りが表示と違う文字列になるなら、表示している候補で区切る
        if let Some(shown) = shown {
            let kept = divide(&reading, Some(&shown));
            if joined(&units) != joined(&kept) {
                units = kept;
            }
        }
        self.join_dictionary_spelling_word(&mut units);
        if let Some(text) = wordless {
            let choice = Choice {
                text,
                candidate: None,
                literal: false,
                note: "",
            };
            units = vec![Unit::new(whole, Some(choice))];
        }
        let mut clauses = ClauseConversion {
            units,
            focus: 0,
            origin: None,
        };
        self.mark_origin(&mut clauses, Kind::Clauses, found);
        Some(clauses)
    }

    /// カタカナの続く文節（「ウォー」+「ドッグスを」）の読みが、合わせて辞書の 1 語（`うぉーどっぐす`）なら、
    /// 1 つの文節にする。Zenzai は辞書の 1 語も短い語をつないで作るので、分けたままではその語を選べない。
    /// 表示する文字列は変えない。
    fn join_dictionary_spelling_word(&mut self, units: &mut Vec<Unit>) {
        let mut start = 0;
        while start + 1 < units.len() {
            let runs = katakana_runs(units.get(start..).unwrap_or_default());
            let mut options = self.options();
            options.zenzai_mode = ZenzaiMode::off();
            options.require_japanese_prediction = PredictionMode::Disabled;
            // 長いものから試す
            let count = runs.into_iter().rev().find_map(|(count, reading)| {
                self.convert_apart(&reading, &options)
                    .iter()
                    .any(|candidate| candidate.data.len() == 1 && reads_as(candidate, &reading))
                    .then_some(count)
            });
            if let Some(joined) = count.and_then(|count| units.get(start..start + count)) {
                let reading: String = joined.iter().map(|unit| unit.reading.as_str()).collect();
                let text: String = joined
                    .iter()
                    .filter_map(|unit| unit.chosen().map(|choice| choice.text.as_str()))
                    .collect();
                let data: Vec<DicdataElement> = joined.iter().flat_map(Unit::words).collect();
                let count = joined.len();
                let length = character_count(&reading);
                let candidate = Candidate::new(
                    text.clone(),
                    0.0,
                    ComposingCount::SurfaceCount(isize::try_from(length).unwrap_or(isize::MAX)),
                    data.last().map_or(501, |element| element.mid),
                    data,
                    true,
                    true,
                );
                let choice = Choice {
                    text,
                    candidate: Some(candidate),
                    literal: false,
                    note: "",
                };
                units.splice(start..start + count, [Unit::new(reading, Some(choice))]);
            }
            start += 1;
        }
    }

    /// `reading` 全体を文節に分ける。`learned` は、学習を反映した読み全体の候補。
    /// エンジンは文節をつないだ語も学習して 1 文節にまとめるので、学習の記憶を参照しない区切りの
    /// ほうが文節が多ければ、そちらで分ける。`left` は、読みの左に確定した単語。
    pub(super) fn divide_reading(
        &mut self,
        reading: &[Character],
        learned: Option<&Candidate>,
        left: &[DicdataElement],
    ) -> Vec<Unit> {
        if !self.learning_enabled() {
            return divide(reading, learned);
        }
        let whole: String = reading.iter().map(Character::as_str).collect();
        let plain = self.convert_without_learning(&whole, left);
        let count = |candidate: Option<&Candidate>| {
            candidate.map_or(1, |candidate| split_clauses(&candidate.data).len())
        };
        if count(learned) >= count(plain.as_ref()) {
            return divide(reading, learned);
        }
        let mut units = divide(reading, plain.as_ref());
        // 全体の文字列が同じなら、どの文節にも学習で変わるところは無い
        if learned.map(|candidate| &candidate.text) != plain.as_ref().map(|c| &c.text) {
            let mut options = self.options();
            let mut left = left.to_vec();
            for unit in &mut units {
                options.left_words.clone_from(&left);
                let found = self
                    .convert_apart(&unit.reading, &options)
                    .into_iter()
                    .find(|candidate| reads_as(candidate, &unit.reading));
                if let Some(candidate) = found {
                    unit.choices = vec![Choice {
                        text: candidate.text.clone(),
                        candidate: Some(candidate),
                        literal: false,
                        note: "",
                    }];
                }
                let words = unit.words();
                if words.is_empty() {
                    left.clear();
                }
                left.extend(words);
            }
        }
        units
    }

    /// 学習の記憶を参照せずに `reading` を変換し、読み全体と一致する最初の候補を返す。
    /// 記憶を参照しない設定に切り替えても、まだ保存していない学習は消えない。
    pub(super) fn convert_without_learning(
        &mut self,
        reading: &str,
        left: &[DicdataElement],
    ) -> Option<Candidate> {
        let mut original = self.options();
        original.left_words = left.to_vec();
        let mut options = original.clone();
        options.learning_type = LearningType::Nothing;
        let candidates = self.convert_apart(reading, &options);
        // 変換を挟まずに学習の保存や登録が来ても効くように、すぐ元に戻す
        self.converter.update_learning_config(LearningConfig {
            learning_type: original.learning_type,
            max_memory_count: original.max_memory_count,
            memory_url: Some(original.memory_directory_url),
        });
        candidates
            .into_iter()
            .find(|candidate| reads_as(candidate, reading))
    }

    /// 注目文節を `offset` 字伸び縮みさせて、後ろの読みは区切り直す。決定済みの文節は越えない。
    pub(super) fn resize_clause(&mut self, clauses: &mut ClauseConversion, offset: isize) {
        let focus = clauses.focus;
        let end = clauses
            .units
            .iter()
            .enumerate()
            .skip(focus + 1)
            .find(|(_, unit)| unit.decided)
            .map_or(clauses.units.len(), |(index, _)| index);
        let Some(rest) = clauses.units.get(focus..end) else {
            return;
        };
        let Some(current) = rest.first().map(|unit| character_count(&unit.reading)) else {
            return;
        };
        let rest = characters(
            &rest
                .iter()
                .map(|unit| unit.reading.as_str())
                .collect::<String>(),
        );
        let length = current.saturating_add_signed(offset).max(1).min(rest.len());
        let Some((head, tail)) = rest.split_at_checked(length) else {
            return;
        };
        // これ以上伸び縮みできないときは、選んだ候補を保つ
        if length == current {
            return;
        }

        let join = |part: &[Character]| part.iter().map(Character::as_str).collect::<String>();
        let mut units = vec![Unit::new(join(head), None)];
        if !tail.is_empty() {
            let reading = join(tail);
            let options = self.options();
            let candidates = self.convert_apart(&reading, &options);
            let found = candidates
                .iter()
                .find(|candidate| reads_as(candidate, &reading));
            units.extend(self.divide_reading(tail, found, &[]));
        }
        clauses.units.splice(focus..end, units);
    }

    /// 文節の候補を並べる。区切ったときの文字列、変換した候補、ひらがな、カタカナの順。
    pub(super) fn list_choices(&mut self, unit: &mut Unit) {
        if unit.listed {
            return;
        }
        for candidate in self.clause_candidates(&unit.reading) {
            if reads_as(&candidate, &unit.reading) {
                unit.push(Choice {
                    text: candidate.text.clone(),
                    candidate: Some(candidate),
                    literal: false,
                    note: "",
                });
            }
        }
        let mut at = chosen::DATE_POSITION.min(unit.choices.len());
        for text in dates::candidates(&unit.reading) {
            // 再変換の元の表記が、同じ日付のことがある
            if unit.choices.iter().all(|choice| choice.text != text) {
                unit.choices.insert(
                    at,
                    Choice {
                        text,
                        candidate: None,
                        literal: true,
                        note: "",
                    },
                );
                at += 1;
            }
        }
        for text in [unit.reading.clone(), unit.reading.to_katakana()] {
            unit.push(Choice {
                text,
                candidate: None,
                literal: false,
                note: "",
            });
        }
        // 0 番目は区切ったときの文字列なので、かなのままでも残す
        let mut index = 0;
        unit.choices.retain(|choice| {
            index += 1;
            index == 1 || !self.is_hidden_kana(&choice.text, &unit.reading)
        });
        if self.settings.proofreading {
            self.proofread_clause(unit);
        }
        // 再変換の 0 番目は元の表記（literal）なので、`push` は同じ文字列の変換した候補も足している
        if let Some((first, rest)) = unit.choices.split_first() {
            if first.literal && rest.iter().any(|choice| choice.text == first.text) {
                let original = first.text.clone();
                let mut index = 0;
                unit.choices.retain(|choice| {
                    index += 1;
                    index == 1 || choice.text != original
                });
            }
        }
        unit.listed = true;
    }

    /// 1 文節の読み `reading` を、辞書と学習で変換した候補。
    pub(super) fn clause_candidates(&mut self, reading: &str) -> Vec<Candidate> {
        let mut options = self.options();
        // ここで Zenzai を有効にするなら、client の `ClientAction::uses_context`
        // （文脈を送る操作の判定）も直すこと
        options.zenzai_mode = ZenzaiMode::off();
        options.require_japanese_prediction = PredictionMode::Disabled;
        options.n_best = CLAUSE_CANDIDATE_COUNT;
        let candidates = self.convert_apart(reading, &options);
        with_capitalized(
            with_english_after_katakana(candidates, &reading.to_katakana()),
            &self.registered_english,
        )
    }

    /// 読み `reading` を、入力中の変換とは別のセッションで変換する。
    /// 同じセッションを使うと、入力中の変換の差分キャッシュが壊れる。
    pub(super) fn convert_apart(
        &mut self,
        reading: &str,
        options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        let result = self.convert_apart_raw(reading, options);
        self.usable(result)
    }

    /// `convert_apart` の、文字セットなどで候補を落とす前の結果。
    pub(super) fn convert_apart_raw(
        &mut self,
        reading: &str,
        options: &ConvertRequestOptions,
    ) -> Vec<Candidate> {
        let mut composing_text = ComposingText::default();
        composing_text.insert_str_at_cursor_position(reading, &InputStyle::Direct);
        let session = self.converter.create_session();
        let result = self.converter.with_session(&session, |converter| {
            converter
                .request_candidates(&composing_text, options)
                .main_results
        });
        self.converter.remove_session(&session);
        result.unwrap_or_default()
    }
}

/// `units` の先頭から続くカタカナの語のうち、2 つ以上の文節にまたがるもの。返すのは (文節の数, 読み)。
/// 最後の文節は、先頭の 1 語がひらがなでもよく、後ろに助詞などが付いていてもよい。
fn katakana_runs(units: &[Unit]) -> Vec<(usize, String)> {
    let mut runs = Vec::new();
    let mut reading = String::new();
    for (index, unit) in units.iter().enumerate() {
        let words = unit.words();
        let katakana = words
            .iter()
            .take_while(|word| word.word == word.ruby)
            .inspect(|word| reading.push_str(&word.ruby.to_hiragana()))
            .count();
        if katakana > 0 && index > 0 {
            runs.push((index + 1, reading.clone()));
        } else if katakana == 0 && !reading.is_empty() {
            // 語の終わりだけがひらがなの別の語になったもの（「ウォードッグ」+「す」）
            if let Some(tail) = words
                .first()
                .filter(|word| word.word == word.ruby.to_hiragana())
            {
                runs.push((index + 1, format!("{reading}{}", tail.word)));
            }
        }
        if katakana == 0 || katakana < words.len() {
            break;
        }
    }
    runs
}

/// 注目を `offset` だけ移した先。決定済みの文節には移らず、未決定が無ければ動かない。
/// ±1 は端の先が反対の端。それより大きい値は端までで、端が決定済みなら内側の未決定まで戻る。
fn moved_focus(clauses: &ClauseConversion, offset: isize) -> usize {
    let count = clauses.units.len();
    let open = |index: &usize| clauses.units.get(*index).is_some_and(|unit| !unit.decided);
    let found = if offset.unsigned_abs() == 1 {
        (1..=count)
            .map(|step| {
                let step = if offset < 0 { count - step } else { step };
                (clauses.focus + step) % count
            })
            .find(open)
    } else {
        let end = clauses
            .focus
            .saturating_add_signed(offset)
            .min(count.saturating_sub(1));
        if offset < 0 {
            (end..count).find(open)
        } else {
            (0..=end).rev().find(open)
        }
    };
    found.unwrap_or(clauses.focus)
}

/// 注目文節が決定済みなら、右、無ければ左の一番近い未決定の文節へ移す。
fn settle_focus(clauses: &mut ClauseConversion) {
    let focus = clauses.focus;
    let open = |index: &usize| clauses.units.get(*index).is_some_and(|unit| !unit.decided);
    if let Some(index) = (focus..clauses.units.len())
        .find(open)
        .or_else(|| (0..focus).rev().find(open))
    {
        clauses.focus = index;
    }
}

/// `index` 番目の文節の読みが、変換対象の何字目で終わるか。
fn reading_end(clauses: &ClauseConversion, index: usize) -> usize {
    clauses
        .units
        .iter()
        .take(index + 1)
        .map(|unit| character_count(&unit.reading))
        .sum()
}

/// 文節の読みをつないだもの。
pub(super) fn readings(clauses: &ClauseConversion) -> String {
    clauses
        .units
        .iter()
        .map(|unit| unit.reading.as_str())
        .collect()
}

/// 読みの先頭 `surface` 文字を打った入力の数。末尾の単独の n のように、後の打鍵で
/// かなが決まる文字は、前の文節の分に入れる。
fn input_boundary(input: &[InputElement], surface: usize) -> usize {
    (0..=input.len())
        .rev()
        .find(|&end| {
            let target = ComposingText::get_convert_target(input.iter().take(end));
            character_count(&target) <= surface
        })
        .unwrap_or(0)
}

/// 読みの先頭 `surface` 文字を取り除く指定。打鍵の切れ目で分けられるときは打鍵の数で指定し、
/// 残りの打鍵（F9・F10 の英字になる）を残す。
fn completed_count(composing_text: &ComposingText, surface: usize) -> ComposingCount {
    let input = composing_text.input();
    let end = input_boundary(input, surface);
    let rest = ComposingText::get_convert_target(input.iter().skip(end));
    let expected: String = characters(composing_text.convert_target())
        .iter()
        .skip(surface)
        .map(ToString::to_string)
        .collect();
    if rest == expected {
        ComposingCount::InputCount(isize::try_from(end).unwrap_or(isize::MAX))
    } else {
        ComposingCount::SurfaceCount(isize::try_from(surface).unwrap_or(isize::MAX))
    }
}

#[cfg(test)]
mod boundary_tests {
    use super::*;

    #[test]
    pub(super) fn keeps_typed_keys_across_a_single_n() {
        for (keys, first, rest) in [("honwo", "hon", "wo"), ("honnwo", "honn", "wo")] {
            let mut composing_text = ComposingText::default();
            composing_text.insert_str_at_cursor_position(keys, &InputStyle::Roman2Kana);
            let end = input_boundary(composing_text.input(), 2);
            assert_eq!(typed_keys(&composing_text.input()[..end]), first);
            composing_text.prefix_complete(&completed_count(&composing_text, 2));
            assert_eq!(composing_text.convert_target(), "を");
            assert_eq!(typed_keys(composing_text.input()), rest);
        }
    }
}
